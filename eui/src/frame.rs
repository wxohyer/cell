//! 视觉框架描述：边距、填充、描边、圆角和阴影。
//!
//! `Frame` 不拥有子控件，它只计算内容区域与外框的关系，并由容器在渲染阶段使用。

use math::{Color32, CornerRadii, Rect, Stroke, Vec2};

use crate::image::{ImageHandle, NineSlice};
use crate::style::{FrameTheme, FrameVisuals, Theme};

/// Theme-managed frame presets shared by Rust and declarative construction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FrameRole {
    #[default]
    None,
    Group,
    Window,
    Canvas,
    Surface,
    Elevated,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NineSliceBrush {
    pub image: ImageHandle,
    pub slice: NineSlice,
    pub tint: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SdfGlow {
    pub color: Color32,
    pub width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SdfBrush {
    pub image: ImageHandle,
    pub slice: NineSlice,
    pub distance_range: f32,
    pub fill: Color32,
    pub stroke: Option<Stroke>,
    pub glow: Option<SdfGlow>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FrameBrush {
    #[default]
    None,
    Solid(Color32),
    NineSlice(NineSliceBrush),
    SdfNineSlice(SdfBrush),
}

/// 描述内容周围的额外空间和视觉装饰。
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
    brush: FrameBrush,
    stroke: Option<Stroke>,
    rounding: CornerRadii,
    shadow: Shadow,
}

/// Normalized rectangles derived from one allocated outer rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameRects {
    pub outer: Rect,
    pub widget: Rect,
    pub fill: Rect,
    pub content: Rect,
}

impl Frame {
    /// A frame without any extra spacing or visuals.
    pub const fn none() -> Self {
        Self {
            inner_margin: Margin::ZERO,
            outer_margin: Margin::ZERO,
            brush: FrameBrush::None,
            stroke: None,
            rounding: CornerRadii::ZERO,
            shadow: Shadow::NONE,
        }
    }

    /// Construct a frame using the defaults for grouped content.
    pub fn group(style: &FrameTheme) -> Self {
        Self::from_style(
            style.spacing.group_inner_margin,
            style.spacing.group_outer_margin,
            style.visuals.group,
        )
    }

    /// Construct a frame using the defaults for floating windows.
    pub fn window(style: &FrameTheme) -> Self {
        Self::from_style(
            style.spacing.window_inner_margin,
            style.spacing.window_outer_margin,
            style.visuals.window,
        )
    }

    /// Construct a frame using the defaults for a free drawing canvas.
    pub fn canvas(style: &FrameTheme) -> Self {
        Self::from_style(
            style.spacing.canvas_margin,
            Margin::ZERO,
            style.visuals.canvas,
        )
    }

    pub fn from_role(role: FrameRole, theme: &Theme) -> Self {
        match role {
            FrameRole::None => Self::none(),
            FrameRole::Group => Self::group(&theme.frame()),
            FrameRole::Window => Self::window(&theme.frame()),
            FrameRole::Canvas => Self::canvas(&theme.frame()),
            FrameRole::Surface => Self::none()
                .with_fill(theme.palette.surface)
                .with_rounding(theme.metrics.corner_radius),
            FrameRole::Elevated => Self::none()
                .with_fill(theme.palette.elevated)
                .with_stroke(Stroke::new(1.0, theme.palette.border))
                .with_rounding(theme.metrics.overlay_corner_radius),
        }
    }

    fn from_style(inner: Margin, outer: Margin, visuals: FrameVisuals) -> Self {
        Self {
            inner_margin: inner,
            outer_margin: outer,
            brush: visuals.fill.map_or(FrameBrush::None, FrameBrush::Solid),
            stroke: visuals.stroke,
            rounding: visuals.rounding,
            shadow: visuals.shadow,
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
        self.brush = fill.into().map_or(FrameBrush::None, FrameBrush::Solid);
        self
    }

    pub fn with_brush(mut self, brush: FrameBrush) -> Self {
        self.brush = brush;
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

    /// Multiply every stored color by the given opacity.
    pub fn multiply_alpha(mut self, alpha: f32) -> Self {
        let alpha = alpha.clamp(0.0, 1.0);
        self.brush = match self.brush {
            FrameBrush::None => FrameBrush::None,
            FrameBrush::Solid(fill) => FrameBrush::Solid(multiply_color_alpha(fill, alpha)),
            FrameBrush::NineSlice(mut brush) => {
                brush.tint = multiply_color_alpha(brush.tint, alpha);
                FrameBrush::NineSlice(brush)
            }
            FrameBrush::SdfNineSlice(mut brush) => {
                brush.fill = multiply_color_alpha(brush.fill, alpha);
                if let Some(mut stroke) = brush.stroke {
                    stroke.color = multiply_color_alpha(stroke.color, alpha);
                    brush.stroke = Some(stroke);
                }
                if let Some(mut glow) = brush.glow {
                    glow.color = multiply_color_alpha(glow.color, alpha);
                    brush.glow = Some(glow);
                }
                FrameBrush::SdfNineSlice(brush)
            }
        };
        if let Some(stroke) = self.stroke {
            self.stroke = Some(Stroke {
                color: multiply_color_alpha(stroke.color, alpha),
                ..stroke
            });
        }
        self.shadow.color = multiply_color_alpha(self.shadow.color, alpha);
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
        match self.brush {
            FrameBrush::Solid(fill) => Some(fill),
            FrameBrush::None | FrameBrush::NineSlice(_) | FrameBrush::SdfNineSlice(_) => None,
        }
    }

    pub const fn brush(&self) -> FrameBrush {
        self.brush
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

    fn stroke_margin(&self) -> Margin {
        Margin::same(self.stroke.map(|stroke| stroke.width).unwrap_or(0.0))
    }

    /// Resolve every frame layer while keeping constrained rectangles valid.
    pub fn layout_rects(&self, outer: Rect) -> FrameRects {
        let widget = self.outer_margin.shrink_rect_clamped(outer);
        let fill = self.stroke_margin().shrink_rect_clamped(widget);
        let content = self.inner_margin.shrink_rect_clamped(fill);
        FrameRects {
            outer,
            widget,
            fill,
            content,
        }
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
        self.layout_rects(outer_rect).content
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

    /// Shrink a rectangle and collapse over-constrained axes at their center.
    pub fn shrink_rect_clamped(self, rect: Rect) -> Rect {
        let shrunk = self.shrink_rect(rect);
        let center = (rect.min + rect.max) * 0.5;
        Rect::from_min_max(
            Vec2::new(
                if shrunk.min.x <= shrunk.max.x {
                    shrunk.min.x
                } else {
                    center.x
                },
                if shrunk.min.y <= shrunk.max.y {
                    shrunk.min.y
                } else {
                    center.y
                },
            ),
            Vec2::new(
                if shrunk.min.x <= shrunk.max.x {
                    shrunk.max.x
                } else {
                    center.x
                },
                if shrunk.min.y <= shrunk.max.y {
                    shrunk.max.y
                } else {
                    center.y
                },
            ),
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
        let style = FrameTheme::default();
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

    #[test]
    fn constrained_rectangles_collapse_without_inverting() {
        let frame = Frame::none()
            .with_inner_margin(Margin::same(20.0))
            .with_outer_margin(Margin::same(20.0))
            .with_stroke(Stroke::new(10.0, Color32::white()));
        let rects = frame.layout_rects(Rect::from_min_max(Vec2::ZERO, Vec2::new(12.0, 8.0)));

        for rect in [rects.widget, rects.fill, rects.content] {
            assert!(rect.min.x <= rect.max.x);
            assert!(rect.min.y <= rect.max.y);
            assert!(rect.width() >= 0.0);
            assert!(rect.height() >= 0.0);
        }
        assert_eq!(rects.content.width(), 0.0);
        assert_eq!(rects.content.height(), 0.0);
    }
}
