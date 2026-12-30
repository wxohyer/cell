//! Theme & quality token stratification (`WireStyleTokens`, `WireQualityConfig`, `GridStyleTokens`).

use cell_graphics::{
    GRID_PATTERN_CROSS, GRID_PATTERN_DOTS, GRID_PATTERN_LINES, GridUniform, WireThemeUniform,
};
use math::{Color32, Rgba, Vec2};
use serde::{Deserialize, Serialize};

fn linear_rgba(color: Color32) -> [f32; 4] {
    let [r, g, b, a] = Rgba::from(color).to_array();
    if a > 1.0e-5 {
        [r / a, g / a, b / a, a]
    } else {
        [0.0, 0.0, 0.0, 0.0]
    }
}

/// Theme-bound wire styling tokens.
///
/// Maps directly into the 16B-aligned [`WireThemeUniform`], so switching themes or
/// tweaking visual sliders updates only the uniform buffer with zero segment rebuilds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WireStyleTokens {
    pub width_scale: f32,
    pub base_half_width_px: f32,
    pub exec_width_multiplier: f32,
    pub feather_sigma_px: f32,
    pub orb_radius_px: f32,
    pub orb_tail_length: f32,
    pub curve_tension: f32,
    pub is_light_theme: bool,
    pub default_color: [u8; 4],
    pub selected_color: [u8; 4],
    pub error_color: [u8; 4],
}

impl Default for WireStyleTokens {
    fn default() -> Self {
        Self::dark()
    }
}

impl WireStyleTokens {
    pub fn dark() -> Self {
        Self {
            width_scale: 1.0,
            base_half_width_px: 1.65,
            exec_width_multiplier: 1.55,
            feather_sigma_px: 1.15,
            orb_radius_px: 7.5,
            orb_tail_length: 0.16,
            curve_tension: 0.45,
            is_light_theme: false,
            default_color: [148, 174, 214, 255],
            selected_color: [255, 204, 77, 255],
            error_color: [246, 68, 76, 255],
        }
    }

    pub fn light() -> Self {
        Self {
            width_scale: 1.0,
            base_half_width_px: 1.75,
            exec_width_multiplier: 1.55,
            feather_sigma_px: 1.10,
            orb_radius_px: 7.0,
            orb_tail_length: 0.16,
            curve_tension: 0.45,
            is_light_theme: true,
            default_color: [78, 96, 126, 255],
            selected_color: [224, 126, 16, 255],
            error_color: [216, 40, 50, 255],
        }
    }

    pub fn from_eui_theme(theme: &eui::Theme) -> Self {
        match theme.mode {
            eui::ThemeMode::Dark => Self::dark(),
            eui::ThemeMode::Light => Self::light(),
        }
    }

    pub fn to_uniform(&self, time_sec: f32) -> WireThemeUniform {
        let to_c32 = |c: [u8; 4]| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
        WireThemeUniform {
            default_color: linear_rgba(to_c32(self.default_color)),
            selected_color: linear_rgba(to_c32(self.selected_color)),
            error_color: linear_rgba(to_c32(self.error_color)),
            metrics: [
                self.width_scale.clamp(0.25, 4.0),
                self.feather_sigma_px.clamp(0.25, 6.0),
                self.orb_radius_px.clamp(1.0, 28.0),
                self.orb_tail_length.clamp(0.02, 0.65),
            ],
            style_flags: [
                self.curve_tension.clamp(0.1, 1.5),
                self.exec_width_multiplier.clamp(1.0, 3.0),
                if self.is_light_theme { 1.0 } else { 0.0 },
                time_sec,
            ],
        }
    }
}

/// Device/performance-tier quality configuration for wire tessellation & batching.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WireQualityConfig {
    /// Screen-space flatness error tolerance in logical pixels (`world_tol = flatness_tol_px / zoom`).
    pub flatness_tol_px: f32,
    /// Maximum De Casteljau recursion depth (`1..=8`).
    pub max_depth: u8,
    /// Enable viewport AABB culling of off-screen wires.
    pub viewport_culling: bool,
    /// Enable decoupled wide-quad orb layer (only submit 2–4 orb-overlapping segments as wide quads).
    pub orb_layer_split: bool,
    /// Periodic dirty rebuild cadence in milliseconds during continuous zoom (`250ms` default).
    pub rebuild_debounce_ms: u64,
}

impl Default for WireQualityConfig {
    fn default() -> Self {
        Self::high()
    }
}

impl WireQualityConfig {
    pub fn high() -> Self {
        Self {
            flatness_tol_px: 0.75,
            max_depth: 6,
            viewport_culling: true,
            orb_layer_split: true,
            rebuild_debounce_ms: 250,
        }
    }

    pub fn balanced() -> Self {
        Self {
            flatness_tol_px: 1.25,
            max_depth: 5,
            viewport_culling: true,
            orb_layer_split: true,
            rebuild_debounce_ms: 250,
        }
    }

    pub fn performance() -> Self {
        Self {
            flatness_tol_px: 2.25,
            max_depth: 4,
            viewport_culling: true,
            orb_layer_split: true,
            rebuild_debounce_ms: 300,
        }
    }

    /// Computes world-space flatness tolerance for a given zoom factor.
    #[inline]
    pub fn world_flatness_tol(&self, zoom: f32) -> f32 {
        (self.flatness_tol_px.max(0.15)) / zoom.max(0.05)
    }
}

/// Infinite grid visual pattern.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GridPattern {
    #[default]
    Dots,
    Cross,
    Lines,
}

impl GridPattern {
    #[inline]
    pub const fn to_gpu_kind(self) -> f32 {
        match self {
            Self::Dots => GRID_PATTERN_DOTS,
            Self::Cross => GRID_PATTERN_CROSS,
            Self::Lines => GRID_PATTERN_LINES,
        }
    }
}

/// Infinite canvas background grid style tokens.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridStyleTokens {
    pub pattern: GridPattern,
    pub base_spacing: f32,
    pub major_subdivisions: f32,
    pub minor_opacity: f32,
    pub major_opacity: f32,
    pub axis_opacity: f32,
    pub vignette_strength: f32,
    pub background: [u8; 4],
    pub minor_color: [u8; 4],
    pub major_color: [u8; 4],
    pub axis_x_color: [u8; 4],
    pub axis_y_color: [u8; 4],
}

impl Default for GridStyleTokens {
    fn default() -> Self {
        Self::dark()
    }
}

impl GridStyleTokens {
    pub fn dark() -> Self {
        Self {
            pattern: GridPattern::Dots,
            base_spacing: 24.0,
            major_subdivisions: 5.0,
            minor_opacity: 0.42,
            major_opacity: 0.72,
            axis_opacity: 0.34,
            vignette_strength: 0.16,
            background: [15, 18, 24, 255],
            minor_color: [56, 68, 86, 255],
            major_color: [86, 102, 128, 255],
            axis_x_color: [216, 76, 84, 255],
            axis_y_color: [66, 196, 118, 255],
        }
    }

    pub fn light() -> Self {
        Self {
            pattern: GridPattern::Dots,
            base_spacing: 24.0,
            major_subdivisions: 5.0,
            minor_opacity: 0.45,
            major_opacity: 0.78,
            axis_opacity: 0.36,
            vignette_strength: 0.08,
            background: [244, 246, 250, 255],
            minor_color: [188, 196, 210, 255],
            major_color: [148, 160, 180, 255],
            axis_x_color: [210, 74, 80, 255],
            axis_y_color: [44, 166, 98, 255],
        }
    }

    pub fn from_eui_theme(theme: &eui::Theme) -> Self {
        match theme.mode {
            eui::ThemeMode::Dark => Self::dark(),
            eui::ThemeMode::Light => Self::light(),
        }
    }

    pub fn to_uniform(
        &self,
        viewport_min: Vec2,
        viewport_size: Vec2,
        view_origin: Vec2,
        zoom: f32,
        dpr: f32,
        srgb_encoded_output: bool,
    ) -> GridUniform {
        let to_c32 = |c: [u8; 4]| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
        GridUniform {
            viewport_min_size: [
                viewport_min.x,
                viewport_min.y,
                viewport_size.x.max(1.0),
                viewport_size.y.max(1.0),
            ],
            camera: [view_origin.x, view_origin.y, zoom.max(0.01), dpr.max(1.0)],
            spacing_lod: [
                self.base_spacing.max(4.0),
                self.major_subdivisions.max(2.0),
                self.pattern.to_gpu_kind(),
                self.vignette_strength.clamp(0.0, 0.5),
            ],
            line_params: [
                self.minor_opacity.clamp(0.0, 1.0),
                self.major_opacity.clamp(0.0, 1.0),
                self.axis_opacity.clamp(0.0, 1.0),
                if srgb_encoded_output { 1.0 } else { 0.0 },
            ],
            background_color: linear_rgba(to_c32(self.background)),
            minor_color: linear_rgba(to_c32(self.minor_color)),
            major_color: linear_rgba(to_c32(self.major_color)),
            axis_x_color: linear_rgba(to_c32(self.axis_x_color)),
            axis_y_color: linear_rgba(to_c32(self.axis_y_color)),
        }
    }
}
