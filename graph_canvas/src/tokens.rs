//! Theme, appearance, interaction, quality, and performance token stratification
//! (`NodeStyleTokens`, `WireStyleTokens`, `WireQualityConfig`, `GridStyleTokens`,
//! `InteractionTokens`, `PerfToggleConfig`, and unified JSON [`StudioPreset`]).

use cell_graphics::{
    GRID_PATTERN_CROSS, GRID_PATTERN_DOTS, GRID_PATTERN_LINES, GridUniform, WireThemeUniform,
};
use math::{Color32, Rgba, Vec2};
use serde::{Deserialize, Serialize};

use crate::camera::GraphCameraConfig;
use crate::dissolve::DissolveConfig;
use crate::field_feedback::PinFieldConfig;
use crate::node_layout::LOD_WIDGET_MIN_ZOOM;
use crate::text::ZoomTextTrackMode;
use crate::touch::TabletTouchConfig;

/// Current JSON schema version for [`StudioPreset`].
pub const STUDIO_PRESET_SCHEMA_VERSION: u32 = 1;

fn linear_rgba(color: Color32) -> [f32; 4] {
    let [r, g, b, a] = Rgba::from(color).to_array();
    if a > 1.0e-5 {
        [r / a, g / a, b / a, a]
    } else {
        [0.0, 0.0, 0.0, 0.0]
    }
}

/// Visual presentation style for node title headers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NodeHeaderStyle {
    /// Colored accent strip along the top edge of the node card.
    #[default]
    ColorBar,
    /// Flat subtle header tinted to match the card body.
    Flat,
    /// Minimal header separated from the body by a thin horizontal accent divider.
    Divider,
}

/// Appearance tokens for 96B `SurfaceInstanceCompact` node shells.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NodeStyleTokens {
    /// Corner radius in logical world px at `zoom = 1.0` (`2..=24`).
    pub corner_radius_px: f32,
    /// Superellipse / Squircle curvature (`0.0` = circular, `0.30` = default squircle, `1.0` = tight).
    pub squircle_curvature: f32,
    /// Multiplier for `erf()` analytical drop-shadow offset & blur (`0.0..=2.5`).
    pub shadow_depth: f32,
    /// Node shell outline stroke width (`0.5..=4.0`).
    pub border_width_px: f32,
    /// Inner rim / top highlight intensity (`0.0..=1.0`).
    pub inner_highlight: f32,
    /// Header presentation variant.
    pub header_style: NodeHeaderStyle,
    /// Selection highlight RGBA color.
    pub selected_color: [u8; 4],
}

impl Default for NodeStyleTokens {
    fn default() -> Self {
        Self::dark()
    }
}

impl NodeStyleTokens {
    pub fn dark() -> Self {
        Self {
            corner_radius_px: 10.0,
            squircle_curvature: 0.30,
            shadow_depth: 1.0,
            border_width_px: 1.15,
            inner_highlight: 0.22,
            header_style: NodeHeaderStyle::ColorBar,
            selected_color: [255, 204, 77, 255],
        }
    }

    pub fn light() -> Self {
        Self {
            corner_radius_px: 10.0,
            squircle_curvature: 0.30,
            shadow_depth: 0.85,
            border_width_px: 1.15,
            inner_highlight: 0.16,
            header_style: NodeHeaderStyle::ColorBar,
            selected_color: [224, 126, 16, 255],
        }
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
    /// Enables decoupled animated pulse orbs on wires.
    pub orb_enabled: bool,
    pub orb_radius_px: f32,
    /// Teardrop pulse tail length in normalized arc length (`0.02..=0.85`).
    pub orb_tail_length: f32,
    /// Pulse travel speed multiplier (`0.0..=4.0`).
    pub orb_speed_scale: f32,
    /// Pulse orb glow intensity multiplier (`0.0..=2.5`).
    pub orb_glow_intensity: f32,
    pub curve_tension: f32,
    /// Debug wireframe overlay drawing each segment's rotated OBB capsule hull.
    pub show_obb_wireframe: bool,
    /// True = dual-stage Early-Z depth deduplication; False = depthless single-pass blend A/B comparison.
    pub use_dual_stage_depth_dedup: bool,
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
            base_half_width_px: 1.50,
            exec_width_multiplier: 1.55,
            feather_sigma_px: 1.15,
            orb_enabled: true,
            orb_radius_px: 6.0,
            orb_tail_length: 0.28,
            orb_speed_scale: 1.0,
            orb_glow_intensity: 1.35,
            curve_tension: 0.45,
            show_obb_wireframe: false,
            use_dual_stage_depth_dedup: true,
            is_light_theme: false,
            default_color: [148, 174, 214, 255],
            selected_color: [255, 204, 77, 255],
            error_color: [246, 68, 76, 255],
        }
    }

    pub fn light() -> Self {
        Self {
            width_scale: 1.0,
            base_half_width_px: 1.60,
            exec_width_multiplier: 1.55,
            feather_sigma_px: 1.10,
            orb_enabled: true,
            orb_radius_px: 6.0,
            orb_tail_length: 0.28,
            orb_speed_scale: 1.0,
            orb_glow_intensity: 1.25,
            curve_tension: 0.45,
            show_obb_wireframe: false,
            use_dual_stage_depth_dedup: true,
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
                self.orb_tail_length.clamp(0.02, 0.85),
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
    /// True = adaptive De Casteljau flatness subdivision; False = fixed uniform segment count A/B mode.
    pub adaptive_subdivision: bool,
    /// Fixed segment count per span when `adaptive_subdivision == false` (`4..=48`).
    pub fixed_segments: u8,
    /// True = incremental `k / N` dirty slice uploads; False = full buffer rebuild A/B mode.
    pub incremental_dirty_upload: bool,
}

impl Default for WireQualityConfig {
    fn default() -> Self {
        Self::high()
    }
}

impl WireQualityConfig {
    pub fn high() -> Self {
        Self {
            flatness_tol_px: 0.45,
            max_depth: 6,
            viewport_culling: true,
            orb_layer_split: true,
            rebuild_debounce_ms: 250,
            adaptive_subdivision: true,
            fixed_segments: 16,
            incremental_dirty_upload: true,
        }
    }

    pub fn balanced() -> Self {
        Self {
            flatness_tol_px: 0.85,
            max_depth: 5,
            viewport_culling: true,
            orb_layer_split: true,
            rebuild_debounce_ms: 250,
            adaptive_subdivision: true,
            fixed_segments: 12,
            incremental_dirty_upload: true,
        }
    }

    pub fn performance() -> Self {
        Self {
            flatness_tol_px: 1.60,
            max_depth: 4,
            viewport_culling: true,
            orb_layer_split: true,
            rebuild_debounce_ms: 300,
            adaptive_subdivision: true,
            fixed_segments: 8,
            incremental_dirty_upload: true,
        }
    }

    /// Computes world-space flatness tolerance for a given zoom factor.
    #[inline]
    pub fn world_flatness_tol(&self, zoom: f32) -> f32 {
        (self.flatness_tol_px.max(0.10)) / zoom.max(0.15)
    }
}

/// Infinite grid visual pattern.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GridPattern {
    Dots,
    Cross,
    #[default]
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
///
/// Defaults use deliberately muted, low-interference alphas (`minor: 0.11-0.12`, `major: 0.21-0.22`)
/// so nodes and colored wires lead visual hierarchy. Legacy high-contrast baselines are preserved
/// via [`GridStyleTokens::dark_classic`] / [`GridStyleTokens::light_classic`] for A/B comparison.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridStyleTokens {
    pub pattern: GridPattern,
    pub base_spacing: f32,
    pub major_subdivisions: f32,
    pub minor_opacity: f32,
    pub major_opacity: f32,
    pub show_origin_axes: bool,
    pub axis_opacity: f32,
    pub vignette_strength: f32,
    /// Multi-level `log(zoom)` crossfade smoothing span (`0.5..=2.0`, default `1.0`).
    pub lod_crossfade_span: f32,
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
    /// Muted, low-distraction dark canvas grid (default).
    pub fn dark() -> Self {
        Self {
            pattern: GridPattern::Lines,
            base_spacing: 24.0,
            major_subdivisions: 5.0,
            minor_opacity: 0.11,
            major_opacity: 0.21,
            show_origin_axes: false,
            axis_opacity: 0.20,
            vignette_strength: 0.14,
            lod_crossfade_span: 1.0,
            background: [15, 18, 24, 255],
            minor_color: [56, 68, 86, 255],
            major_color: [86, 102, 128, 255],
            axis_x_color: [216, 76, 84, 255],
            axis_y_color: [66, 196, 118, 255],
        }
    }

    /// Muted, low-distraction light canvas grid (default).
    pub fn light() -> Self {
        Self {
            pattern: GridPattern::Lines,
            base_spacing: 24.0,
            major_subdivisions: 5.0,
            minor_opacity: 0.12,
            major_opacity: 0.22,
            show_origin_axes: false,
            axis_opacity: 0.22,
            vignette_strength: 0.06,
            lod_crossfade_span: 1.0,
            background: [244, 246, 250, 255],
            minor_color: [188, 196, 210, 255],
            major_color: [148, 160, 180, 255],
            axis_x_color: [210, 74, 80, 255],
            axis_y_color: [44, 166, 98, 255],
        }
    }

    /// Original high-contrast dark grid baseline for A/B visual comparison.
    pub fn dark_classic() -> Self {
        Self {
            minor_opacity: 0.42,
            major_opacity: 0.72,
            axis_opacity: 0.34,
            vignette_strength: 0.16,
            ..Self::dark()
        }
    }

    /// Original high-contrast light grid baseline for A/B visual comparison.
    pub fn light_classic() -> Self {
        Self {
            minor_opacity: 0.45,
            major_opacity: 0.78,
            axis_opacity: 0.36,
            vignette_strength: 0.08,
            ..Self::light()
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
        let eff_axis = if self.show_origin_axes {
            self.axis_opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        GridUniform {
            viewport_min_size: [
                viewport_min.x,
                viewport_min.y,
                viewport_size.x.max(1.0),
                viewport_size.y.max(1.0),
            ],
            camera: [view_origin.x, view_origin.y, zoom.max(0.01), dpr.max(1.0)],
            spacing_lod: [
                (self.base_spacing * self.lod_crossfade_span.clamp(0.5, 2.0)).max(4.0),
                self.major_subdivisions.max(2.0),
                self.pattern.to_gpu_kind(),
                self.vignette_strength.clamp(0.0, 0.5),
            ],
            line_params: [
                self.minor_opacity.clamp(0.0, 1.0),
                self.major_opacity.clamp(0.0, 1.0),
                eff_axis,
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

/// Converged interaction tokens covering camera physics, tablet anti-occlusion, pin distance fields,
/// and deletion visual effects.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteractionTokens {
    pub camera: GraphCameraConfig,
    pub touch: TabletTouchConfig,
    pub pin_field: PinFieldConfig,
    /// Node/wire deletion visual effects (particle dissolve & wire retraction; enabled by default).
    pub dissolve: DissolveConfig,
    /// Enables macOS trackpad `ScrollPhase::Momentum` inertia pass-through.
    pub trackpad_momentum_enabled: bool,
    /// Enables drag-box marquee multi-selection on empty canvas (with Shift or primary mode).
    pub marquee_select_enabled: bool,
    /// Enables edge auto-pan when dragging nodes near viewport borders.
    pub edge_auto_pan_enabled: bool,
}

impl Default for InteractionTokens {
    fn default() -> Self {
        Self {
            camera: GraphCameraConfig::default(),
            touch: TabletTouchConfig::default(),
            pin_field: PinFieldConfig::default(),
            dissolve: DissolveConfig::default(),
            trackpad_momentum_enabled: true,
            marquee_select_enabled: true,
            edge_auto_pan_enabled: true,
        }
    }
}

/// 8-item A/B performance toggle suite shared between `graph_studio` and production hosts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerfToggleConfig {
    /// 1. Viewport AABB culling for off-screen nodes & wires.
    pub viewport_culling: bool,
    /// 2. Early-Z opaque node depth prepass + depth-tested grid & wire feathering.
    pub early_z_enabled: bool,
    /// 3. Decoupled wide-quad orb layer (2-4 segments) vs full-wire wide quads.
    pub orb_layer_split: bool,
    /// 4. Adaptive De Casteljau flatness subdivision vs fixed segment count.
    pub adaptive_subdivision: bool,
    /// 5. Incremental `k / N` dirty slice upload vs full wire buffer rebuild.
    pub incremental_dirty_upload: bool,
    /// 6. `< 8-9px` smooth text LOD fade-out.
    pub text_lod_fade_enabled: bool,
    /// 7. Text rendering track (`MSDF` vs `ALPHA8` vs `150ms` settle dual-track).
    pub text_track_mode: ZoomTextTrackMode,
    /// 8. Embedded node slot widget LOD mount zoom threshold (`0.45` default).
    pub lod_widget_min_zoom: f32,
}

impl Default for PerfToggleConfig {
    fn default() -> Self {
        Self {
            viewport_culling: true,
            early_z_enabled: true,
            orb_layer_split: true,
            adaptive_subdivision: true,
            incremental_dirty_upload: true,
            text_lod_fade_enabled: true,
            text_track_mode: ZoomTextTrackMode::MsdfPrimary,
            lod_widget_min_zoom: LOD_WIDGET_MIN_ZOOM,
        }
    }
}

/// Unified versioned JSON preset capturing all `graph_canvas` visual, interaction, and perf tokens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudioPreset {
    pub schema_version: u32,
    pub name: String,
    pub dark_theme: bool,
    pub node_style: NodeStyleTokens,
    pub wire_style: WireStyleTokens,
    pub wire_quality: WireQualityConfig,
    pub grid_style: GridStyleTokens,
    pub interaction: InteractionTokens,
    pub perf: PerfToggleConfig,
}

impl Default for StudioPreset {
    fn default() -> Self {
        Self::dark_default()
    }
}

impl StudioPreset {
    pub fn dark_default() -> Self {
        Self {
            schema_version: STUDIO_PRESET_SCHEMA_VERSION,
            name: "Default Dark (Muted Grid)".into(),
            dark_theme: true,
            node_style: NodeStyleTokens::dark(),
            wire_style: WireStyleTokens::dark(),
            wire_quality: WireQualityConfig::high(),
            grid_style: GridStyleTokens::dark(),
            interaction: InteractionTokens::default(),
            perf: PerfToggleConfig::default(),
        }
    }

    pub fn light_default() -> Self {
        Self {
            schema_version: STUDIO_PRESET_SCHEMA_VERSION,
            name: "Default Light (Muted Grid)".into(),
            dark_theme: false,
            node_style: NodeStyleTokens::light(),
            wire_style: WireStyleTokens::light(),
            wire_quality: WireQualityConfig::high(),
            grid_style: GridStyleTokens::light(),
            interaction: InteractionTokens::default(),
            perf: PerfToggleConfig::default(),
        }
    }

    /// Serializes this preset to pretty-printed JSON for export or clipboard/file persistence.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a preset from JSON, gracefully filling any omitted fields via `#[serde(default)]`.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_grid_tokens_use_muted_low_interference_alphas() {
        let dark = GridStyleTokens::dark();
        assert_eq!(dark.pattern, GridPattern::Lines);
        assert!(!dark.show_origin_axes);
        assert!(dark.minor_opacity >= 0.08 && dark.minor_opacity <= 0.14);
        assert!(dark.major_opacity >= 0.16 && dark.major_opacity <= 0.24);
        let dark_classic = GridStyleTokens::dark_classic();
        assert!(dark_classic.minor_opacity > 0.35 && dark_classic.major_opacity > 0.65);

        let light = GridStyleTokens::light();
        assert_eq!(light.pattern, GridPattern::Lines);
        assert!(!light.show_origin_axes);
        assert!(light.minor_opacity >= 0.08 && light.minor_opacity <= 0.14);
        assert!(light.major_opacity >= 0.16 && light.major_opacity <= 0.24);
    }

    #[test]
    fn studio_preset_json_roundtrip_and_orb_tail_extension() {
        let mut preset = StudioPreset::dark_default();
        preset.name = "Custom Neon Orb".into();
        preset.wire_style.orb_tail_length = 0.82;
        preset.wire_style.orb_speed_scale = 1.75;
        preset.wire_style.orb_glow_intensity = 1.4;
        preset.perf.early_z_enabled = false;
        preset.perf.lod_widget_min_zoom = 0.60;
        preset.interaction.pin_field.exec_attract_radius_world = 52.0;

        let u = preset.wire_style.to_uniform(1.0);
        assert!((u.metrics[3] - 0.82).abs() < 1.0e-5, "orb_tail_length up to 0.85 must pass through");

        let json = preset.to_json_pretty().expect("serialize preset");
        let parsed = StudioPreset::from_json(&json).expect("deserialize preset");
        assert_eq!(parsed, preset);

        // Partial legacy JSON must fill defaults cleanly via #[serde(default)].
        let partial = StudioPreset::from_json(r#"{"name":"Minimal"}"#).expect("partial json");
        assert_eq!(partial.name, "Minimal");
        assert_eq!(partial.schema_version, STUDIO_PRESET_SCHEMA_VERSION);
        assert!(partial.perf.early_z_enabled);
    }
}
