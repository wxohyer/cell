//! 可复用的主题样式，集中描述间距、颜色、描边、圆角和阴影。

use math::{Color32, CornerRadii, Stroke, Vec2};

use crate::{
    frame::{Margin, Shadow},
    motion::MotionTheme,
};

/// High-level color-scheme selection for a complete EUI theme.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// Semantic colors shared by widgets. Widgets consume roles instead of
/// embedding product-specific color constants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemePalette {
    pub canvas: Color32,
    pub surface: Color32,
    pub elevated: Color32,
    pub field: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
}

/// Shared dimensions from the widget-system design language.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeMetrics {
    pub control_height_compact: f32,
    pub control_height: f32,
    pub control_height_emphasized: f32,
    pub corner_radius: f32,
    pub overlay_corner_radius: f32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub spacing: f32,
}

/// Complete runtime-selectable EUI theme.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub mode: ThemeMode,
    pub palette: ThemePalette,
    pub metrics: ThemeMetrics,
    pub frames: Style,
    pub motion: MotionTheme,
}

impl Theme {
    /// Approved dark editor palette from the EUI widget-system design.
    pub fn dark() -> Self {
        let palette = ThemePalette {
            canvas: Color32::from_rgb(0x0f, 0x13, 0x18),
            surface: Color32::from_rgb(0x1a, 0x1f, 0x27),
            elevated: Color32::from_rgb(0x22, 0x2a, 0x34),
            field: Color32::from_rgb(0x11, 0x16, 0x1d),
            border: Color32::from_rgb(0x3a, 0x45, 0x53),
            text: Color32::from_rgb(0xe7, 0xed, 0xf5),
            muted: Color32::from_rgb(0x93, 0xa0, 0xb2),
            accent: Color32::from_rgb(0x3f, 0xb2, 0xff),
            success: Color32::from_rgb(0x58, 0xd8, 0x8b),
            warning: Color32::from_rgb(0xf2, 0xb8, 0x4b),
            danger: Color32::from_rgb(0xeb, 0x5d, 0x64),
        };
        Self {
            mode: ThemeMode::Dark,
            palette,
            metrics: ThemeMetrics::default(),
            frames: Style::from_theme(ThemeMode::Dark, palette),
            motion: MotionTheme::default(),
        }
    }

    /// Neutral light counterpart. The dark palette remains the design source
    /// of truth; these roles keep contrast and semantic meaning equivalent.
    pub fn light() -> Self {
        let palette = ThemePalette {
            canvas: Color32::from_rgb(0xf4, 0xf7, 0xfa),
            surface: Color32::from_rgb(0xff, 0xff, 0xff),
            elevated: Color32::from_rgb(0xf0, 0xf4, 0xf8),
            field: Color32::from_rgb(0xf8, 0xfa, 0xfc),
            border: Color32::from_rgb(0xc5, 0xcf, 0xda),
            text: Color32::from_rgb(0x1b, 0x24, 0x2e),
            muted: Color32::from_rgb(0x62, 0x70, 0x80),
            accent: Color32::from_rgb(0x00, 0x78, 0xd4),
            success: Color32::from_rgb(0x1f, 0x91, 0x55),
            warning: Color32::from_rgb(0xb7, 0x6e, 0x00),
            danger: Color32::from_rgb(0xc4, 0x2b, 0x34),
        };
        Self {
            mode: ThemeMode::Light,
            palette,
            metrics: ThemeMetrics::default(),
            frames: Style::from_theme(ThemeMode::Light, palette),
            motion: MotionTheme::default(),
        }
    }

    pub fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.motion = self.motion.with_reduced_motion(reduced_motion);
        self
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

impl Default for ThemeMetrics {
    fn default() -> Self {
        Self {
            control_height_compact: 28.0,
            control_height: 32.0,
            control_height_emphasized: 40.0,
            corner_radius: 6.0,
            overlay_corner_radius: 10.0,
            focus_ring_width: 2.0,
            focus_ring_gap: 2.0,
            spacing: 8.0,
        }
    }
}

/// 用于构建统一视觉框架的共享样式信息。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Style {
    pub spacing: Spacing,
    pub visuals: Visuals,
}

impl Style {
    pub fn from_theme(mode: ThemeMode, palette: ThemePalette) -> Self {
        let shadow = if mode == ThemeMode::Dark {
            Shadow {
                offset: Vec2::new(0.0, 8.0),
                spread: 2.0,
                blur: 24.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 150),
            }
        } else {
            Shadow {
                offset: Vec2::new(0.0, 6.0),
                spread: 1.0,
                blur: 18.0,
                color: Color32::from_rgba_unmultiplied(35, 50, 65, 45),
            }
        };
        Self {
            spacing: Spacing::default(),
            visuals: Visuals {
                none: FrameVisuals::none(),
                group: FrameVisuals {
                    fill: Some(palette.surface),
                    stroke: Some(Stroke::new(1.0, palette.border)),
                    rounding: CornerRadii::same(6.0),
                    shadow: Shadow::NONE,
                },
                window: FrameVisuals {
                    fill: Some(palette.elevated),
                    stroke: Some(Stroke::new(1.0, palette.border)),
                    rounding: CornerRadii::same(10.0),
                    shadow,
                },
                canvas: FrameVisuals {
                    fill: Some(palette.canvas),
                    stroke: None,
                    rounding: CornerRadii::ZERO,
                    shadow: Shadow::NONE,
                },
            },
        }
    }
}

/// 定义不同 Frame 类别使用的默认间距。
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
            group_inner_margin: Margin::symmetric(8.0, 5.0),
            group_outer_margin: Margin::same(4.0),
            window_inner_margin: Margin::symmetric(10.0, 10.0),
            window_outer_margin: Margin::same(6.0),
            canvas_margin: Margin::same(0.0),
        }
    }
}

/// 常用 Frame 变体的视觉默认值。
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
                fill: Some(Color32::from_rgb(37, 40, 46)),
                stroke: Some(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 25),
                )),
                rounding: CornerRadii::same(5.0),
                shadow: Shadow::NONE,
            },
            window: FrameVisuals {
                fill: Some(Color32::from_rgb(28, 30, 36)),
                stroke: Some(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 45),
                )),
                rounding: CornerRadii::same(6.0),
                shadow: Shadow {
                    offset: Vec2::new(6.0, 6.0),
                    spread: 6.0,
                    blur: 18.0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 160),
                },
            },
            canvas: FrameVisuals {
                fill: Some(Color32::from_rgb(20, 22, 26)),
                stroke: None,
                rounding: CornerRadii::same(4.0),
                shadow: Shadow::NONE,
            },
        }
    }
}

/// 某一种 Frame 变体的视觉配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameVisuals {
    pub fill: Option<Color32>,
    pub stroke: Option<Stroke>,
    pub rounding: CornerRadii,
    pub shadow: Shadow,
}

impl FrameVisuals {
    pub const fn none() -> Self {
        Self {
            fill: None,
            stroke: None,
            rounding: CornerRadii::ZERO,
            shadow: Shadow::NONE,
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

    #[test]
    fn themes_expose_semantic_roles_and_motion_preferences() {
        let dark = Theme::dark();
        let light = Theme::light().with_reduced_motion(true);

        assert_eq!(dark.palette.canvas, Color32::from_rgb(0x0f, 0x13, 0x18));
        assert_ne!(dark.palette.text, light.palette.text);
        assert_eq!(dark.metrics.control_height, 32.0);
        assert!(light.motion.reduced_motion);
    }
}
