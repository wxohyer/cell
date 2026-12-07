//! Centralized visual metrics and interaction geometry theme for the Blueprint canvas.
//!
//! Replaces scattered hardcoded pixel/stroke constants in `blueprint_paint.rs` and
//! `blueprint_surface.rs` so painting, hit-testing, and future theme overrides share
//! one single source of truth.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlueprintCanvasTheme {
    pub node_header_height: f32,
    pub node_pin_top: f32,
    pub node_pin_gap: f32,
    pub interface_header_height: f32,
    pub interface_pin_top: f32,
    pub interface_pin_gap: f32,
    pub wire_min_segments: usize,
    pub wire_max_segments: usize,
    pub wire_target_segment_length: f32,
    pub wire_core_width: f32,
    pub wire_feather_width: f32,
    pub wire_feather_alpha_scale: f32,
    pub wire_ring_width: f32,
    pub min_canvas_zoom: f32,
    pub max_canvas_zoom: f32,
    pub disconnect_icon_half_size: f32,
}

impl BlueprintCanvasTheme {
    pub const DEFAULT: Self = Self {
        node_header_height: 30.0,
        node_pin_top: 48.0,
        node_pin_gap: 24.0,
        interface_header_height: 54.0,
        interface_pin_top: 76.0,
        interface_pin_gap: 28.0,
        wire_min_segments: 24,
        wire_max_segments: 96,
        wire_target_segment_length: 10.0,
        wire_core_width: 2.05,
        wire_feather_width: 2.75,
        wire_feather_alpha_scale: 0.42,
        wire_ring_width: 2.0,
        min_canvas_zoom: 0.1,
        max_canvas_zoom: 8.0,
        disconnect_icon_half_size: 9.0,
    };
}

impl Default for BlueprintCanvasTheme {
    fn default() -> Self {
        Self::DEFAULT
    }
}
