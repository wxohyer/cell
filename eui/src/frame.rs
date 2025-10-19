use math::{Color32, CornerRadii, Rect, Stroke, Vec2};

use crate::atlas::UiAssetId;

use crate::style::{FrameVisuals, Style};

/// Defines extra space and visuals around some content.
///
/// ```text
/// +-----------------^-------------------------------------- -+
/// |                 | outer_margin                        | |
/// |    +------------v----^------------------------------+ | |
/// |    |                 | stroke width                 | | |
/// |    |    +------------v---^---------------------+    | | |
/// |    |    |                | inner_margin        |    | | |
/// |    |    |    +-----------v----------------+    |    | | |
/// |    |    |    |             ^              |    |    | | |
/// |    |    |    |             |              |    |    | | |
/// |    |    |    |<------ content_size ------>|    |    | | |
/// |    |    |    |             |              |    |    | | |
/// |    |    |    |             v              |    |    | | |
/// |    |    |    +------- content_rect -------+    |    | | |
/// |    |    |                                      |    | | |
/// |    |    +-------------fill_rect ---------------+    | | |
/// |    |                                                | | |
/// |    +----------------- widget_rect ------------------+ | |
/// |                                                      | |
/// +---------------------- outer_rect ----------------------+ |
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    inner_margin: Margin,
    outer_margin: Margin,
    fill: Option<Color32>,
    stroke: Option<Stroke>,
    rounding: CornerRadii,
    shadow: Shadow,
    nine_patch: Option<NinePatchDescriptor>,
}

/// Describes how to render a frame using a nine-patch texture layout.
///
/// Corner tint order follows `[BottomLeft, BottomRight, TopRight, TopLeft]`.
/// Edge tints follow `[Bottom, Right, Top, Left]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NinePatchDescriptor {
    pub border: Margin,
    pub corner_asset: UiAssetId,
    pub edge_horizontal_asset: UiAssetId,
    pub edge_vertical_asset: UiAssetId,
    pub corner_tints: [Color32; 4],
    pub edge_tints: [Color32; 4],
    pub center_fill: Option<Color32>,
}

impl NinePatchDescriptor {
    /// Creates a high-contrast, anti-aliased frame descriptor using built-in assets.
    pub fn elevated() -> Self {
        let border = Margin::same(18.0);
        Self {
            border,
            corner_asset: UiAssetId::FrameCorner,
            edge_horizontal_asset: UiAssetId::FrameEdgeHorizontal,
            edge_vertical_asset: UiAssetId::FrameEdgeVertical,
            corner_tints: [
                Color32::from_rgba_unmultiplied(32, 34, 46, 200),
                Color32::from_rgba_unmultiplied(32, 34, 46, 200),
                Color32::from_rgba_unmultiplied(210, 220, 250, 220),
                Color32::from_rgba_unmultiplied(210, 220, 250, 220),
            ],
            edge_tints: [
                Color32::from_rgba_unmultiplied(24, 26, 38, 220),
                Color32::from_rgba_unmultiplied(28, 30, 42, 200),
                Color32::from_rgba_unmultiplied(220, 230, 255, 210),
                Color32::from_rgba_unmultiplied(205, 214, 244, 200),
            ],
            center_fill: Some(Color32::from_rgb(30, 34, 48)),
        }
    }
}

impl Frame {
    /// A frame without any extra spacing or visuals.
    pub const fn none() -> Self {
        Self {
            inner_margin: Margin::ZERO,
            outer_margin: Margin::ZERO,
            fill: None,
            stroke: None,
            rounding: CornerRadii::ZERO,
            shadow: Shadow::NONE,
            nine_patch: None,
        }
    }

    /// Construct a frame using the defaults for grouped content.
    pub fn group(style: &Style) -> Self {
        Self::from_style(
            style.spacing.group_inner_margin,
            style.spacing.group_outer_margin,
            style.visuals.group,
        )
    }

    /// Construct a frame using the defaults for floating windows.
    pub fn window(style: &Style) -> Self {
        Self::from_style(
            style.spacing.window_inner_margin,
            style.spacing.window_outer_margin,
            style.visuals.window,
        )
    }

    /// Construct a frame using the defaults for a free drawing canvas.
    pub fn canvas(style: &Style) -> Self {
        Self::from_style(
            style.spacing.canvas_margin,
            Margin::ZERO,
            style.visuals.canvas,
        )
    }

    fn from_style(inner: Margin, outer: Margin, visuals: FrameVisuals) -> Self {
        Self {
            inner_margin: inner,
            outer_margin: outer,
            fill: visuals.fill,
            stroke: visuals.stroke,
            rounding: visuals.rounding,
            shadow: visuals.shadow,
            nine_patch: visuals.nine_patch,
        }
    }

    /// Replace the inner margin.
    pub fn with_inner_margin(mut self, margin: Margin) -> Self {
        self.inner_margin = margin;
        self
    }

    /// Replace the outer margin.
    pub fn with_outer_margin(mut self, margin: Margin) -> Self {
        self.outer_margin = margin;
        self
    }

    /// Set the fill color.
    pub fn with_fill(mut self, fill: impl Into<Option<Color32>>) -> Self {
        self.fill = fill.into();
        self
    }

    /// Set the stroke style.
    pub fn with_stroke(mut self, stroke: impl Into<Option<Stroke>>) -> Self {
        self.stroke = stroke.into();
        self
    }

    /// Set the corner radii used for rendering the frame background.
    pub fn with_rounding(mut self, rounding: impl Into<CornerRadii>) -> Self {
        self.rounding = rounding.into();
        self
    }

    /// Replace the shadow configuration.
    pub fn with_shadow(mut self, shadow: Shadow) -> Self {
        self.shadow = shadow;
        self
    }

    /// Configure the nine-patch descriptor used for rendering the frame background.
    pub fn with_nine_patch(mut self, nine_patch: impl Into<Option<NinePatchDescriptor>>) -> Self {
        self.nine_patch = nine_patch.into();
        self
    }

    /// Multiply every stored color by the given opacity.
    pub fn multiply_alpha(mut self, alpha: f32) -> Self {
        let alpha = alpha.clamp(0.0, 1.0);
        if let Some(fill) = self.fill {
            self.fill = Some(multiply_color_alpha(fill, alpha));
        }
        if let Some(stroke) = self.stroke {
            self.stroke = Some(Stroke {
                color: multiply_color_alpha(stroke.color, alpha),
                ..stroke
            });
        }
        self.shadow.color = multiply_color_alpha(self.shadow.color, alpha);
        if let Some(nine_patch) = self.nine_patch.as_mut() {
            for tint in &mut nine_patch.corner_tints {
                *tint = multiply_color_alpha(*tint, alpha);
            }
            for tint in &mut nine_patch.edge_tints {
                *tint = multiply_color_alpha(*tint, alpha);
            }
            if let Some(fill) = nine_patch.center_fill {
                nine_patch.center_fill = Some(multiply_color_alpha(fill, alpha));
            }
        }
        self
    }

    /// Access the inner margin.
    pub const fn inner_margin(&self) -> Margin {
        self.inner_margin
    }

    /// Access the outer margin.
    pub const fn outer_margin(&self) -> Margin {
        self.outer_margin
    }

    /// The configured fill color, if any.
    pub const fn fill(&self) -> Option<Color32> {
        self.fill
    }

    /// The configured stroke, if any.
    pub const fn stroke(&self) -> Option<Stroke> {
        self.stroke
    }

    /// The corner radii applied to the frame.
    pub const fn rounding(&self) -> CornerRadii {
        self.rounding
    }

    /// Access the configured shadow.
    pub const fn shadow(&self) -> Shadow {
        self.shadow
    }

    /// Access the configured nine-patch descriptor, if any.
    pub fn nine_patch(&self) -> Option<&NinePatchDescriptor> {
        self.nine_patch.as_ref()
    }

    fn stroke_margin(&self) -> Margin {
        Margin::same(self.stroke.map(|stroke| stroke.width).unwrap_or(0.0))
    }

    /// Total margin contribution (inner + stroke + outer).
    pub fn total_margin(&self) -> Margin {
        self.inner_margin + self.stroke_margin() + self.outer_margin
    }

    /// Expand the provided content rect to the fill rect.
    pub fn fill_rect(&self, content_rect: Rect) -> Rect {
        self.inner_margin.expand_rect(content_rect)
    }

    /// Expand the provided content rect to the interactive widget rect.
    pub fn widget_rect(&self, content_rect: Rect) -> Rect {
        self.stroke_margin()
            .expand_rect(self.fill_rect(content_rect))
    }

    /// Expand the provided content rect to the outer rect reserved in parent layout.
    pub fn outer_rect(&self, content_rect: Rect) -> Rect {
        self.outer_margin
            .expand_rect(self.widget_rect(content_rect))
    }

    /// Shrink an outer rect back to the content rect.
    pub fn content_rect_from_outer(&self, outer_rect: Rect) -> Rect {
        let widget = self.outer_margin.shrink_rect(outer_rect);
        let fill = self.stroke_margin().shrink_rect(widget);
        self.inner_margin.shrink_rect(fill)
    }
}

/// Extra space applied on each side of a rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Margin {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl Margin {
    pub const ZERO: Self = Self::same(0.0);

    pub const fn new(left: f32, right: f32, top: f32, bottom: f32) -> Self {
        Self {
            left,
            right,
            top,
            bottom,
        }
    }

    pub const fn same(value: f32) -> Self {
        Self::new(value, value, value, value)
    }

    pub const fn symmetric(horizontal: f32, vertical: f32) -> Self {
        Self::new(horizontal, horizontal, vertical, vertical)
    }

    pub fn horizontal(self) -> f32 {
        self.left + self.right
    }

    pub fn vertical(self) -> f32 {
        self.top + self.bottom
    }

    pub fn expand_rect(self, rect: Rect) -> Rect {
        Rect::from_min_max(
            Vec2::new(rect.min.x - self.left, rect.min.y - self.top),
            Vec2::new(rect.max.x + self.right, rect.max.y + self.bottom),
        )
    }

    pub fn shrink_rect(self, rect: Rect) -> Rect {
        Rect::from_min_max(
            Vec2::new(rect.min.x + self.left, rect.min.y + self.top),
            Vec2::new(rect.max.x - self.right, rect.max.y - self.bottom),
        )
    }
}

impl Default for Margin {
    fn default() -> Self {
        Self::ZERO
    }
}

impl core::ops::Add for Margin {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::new(
            self.left + rhs.left,
            self.right + rhs.right,
            self.top + rhs.top,
            self.bottom + rhs.bottom,
        )
    }
}

impl core::ops::AddAssign for Margin {
    fn add_assign(&mut self, rhs: Self) {
        self.left += rhs.left;
        self.right += rhs.right;
        self.top += rhs.top;
        self.bottom += rhs.bottom;
    }
}

/// Drop shadow parameters applied to a frame background.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub offset: Vec2,
    pub spread: f32,
    pub blur: f32,
    pub color: Color32,
}

impl Shadow {
    pub const NONE: Self = Self {
        offset: Vec2::new(0.0, 0.0),
        spread: 0.0,
        blur: 0.0,
        color: Color32::transparent(),
    };
}

fn multiply_color_alpha(color: Color32, alpha: f32) -> Color32 {
    let [r, g, b, a] = color.to_rgba();
    let new_alpha = ((a as f32 * alpha).round().clamp(0.0, 255.0)) as u8;
    Color32::from_rgba_unmultiplied(r, g, b, new_alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_follow_expected_expansion() {
        let style = Style::default();
        let frame = Frame::group(&style)
            .with_inner_margin(Margin::symmetric(4.0, 2.0))
            .with_outer_margin(Margin::same(3.0))
            .with_stroke(Stroke::new(2.0, Color32::white()));

        let content = Rect::from_min_max(Vec2::new(10.0, 10.0), Vec2::new(30.0, 30.0));
        let fill = frame.fill_rect(content);
        let widget = frame.widget_rect(content);
        let outer = frame.outer_rect(content);

        assert_eq!(fill.min, Vec2::new(6.0, 8.0));
        assert_eq!(fill.max, Vec2::new(34.0, 32.0));
        assert_eq!(widget.min, Vec2::new(4.0, 6.0));
        assert_eq!(widget.max, Vec2::new(36.0, 34.0));
        assert_eq!(outer.min, Vec2::new(1.0, 3.0));
        assert_eq!(outer.max, Vec2::new(39.0, 37.0));

        let reconstructed = frame.content_rect_from_outer(outer);
        assert_eq!(reconstructed, content);
    }

    #[test]
    fn multiply_alpha_scales_all_colors() {
        let shadow_color = Color32::from_rgba_unmultiplied(10, 20, 30, 200);
        let frame = Frame::none()
            .with_fill(Color32::from_rgba_unmultiplied(100, 110, 120, 220))
            .with_stroke(Stroke::new(
                4.0,
                Color32::from_rgba_unmultiplied(30, 40, 50, 180),
            ))
            .with_shadow(Shadow {
                offset: Vec2::new(1.0, 1.0),
                spread: 2.0,
                blur: 6.0,
                color: shadow_color,
            })
            .multiply_alpha(0.5);

        assert_eq!(frame.fill().unwrap().to_rgba()[3], 110);
        assert_eq!(frame.stroke().unwrap().color.to_rgba()[3], 90);
        assert_eq!(frame.shadow().color.to_rgba()[3], 100);
    }
}
