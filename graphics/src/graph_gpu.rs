//! Domain-agnostic node-graph GPU POD structures (`#[repr(C)]`, `bytemuck::Pod`).
//!
//! Zero `wgpu`, `winit`, `eui`, or `blueprint*` dependencies — pure CPU-side byte-exact
//! layouts shared between `graph_canvas` and `render::ui::graph`.

use bytemuck::{Pod, Zeroable};
use math::Color32;

/// Wire segment flag bits for [`WireSegInstance::flags`].
pub const WIRE_FLAG_SELECTED: u32 = 1 << 0;
pub const WIRE_FLAG_HOVERED: u32 = 1 << 1;
pub const WIRE_FLAG_ERROR: u32 = 1 << 2;
pub const WIRE_FLAG_EXEC_FLOW: u32 = 1 << 3;
pub const WIRE_FLAG_ORB_LAYER: u32 = 1 << 4;
pub const WIRE_FLAG_DIMMED: u32 = 1 << 5;
pub const WIRE_FLAG_PREVIEW: u32 = 1 << 6;

/// Pin shape kinds for [`GraphPinInstance::shape_kind`].
pub const PIN_SHAPE_CIRCLE: u32 = 0;
pub const PIN_SHAPE_EXEC_ARROW: u32 = 1;
pub const PIN_SHAPE_DIAMOND: u32 = 2;
pub const PIN_SHAPE_SQUARE: u32 = 3;
pub const PIN_SHAPE_HOLLOW_RING: u32 = 4;
pub const PIN_SHAPE_REROUTE_DOT: u32 = 5;

/// Pin state flag bits for [`GraphPinInstance::state_flags`].
pub const PIN_STATE_CONNECTED: u32 = 1 << 0;
pub const PIN_STATE_HOVERED: u32 = 1 << 1;
pub const PIN_STATE_SELECTED: u32 = 1 << 2;
pub const PIN_STATE_COMPATIBLE: u32 = 1 << 3;
pub const PIN_STATE_INCOMPATIBLE_DIM: u32 = 1 << 4;
pub const PIN_STATE_ERROR: u32 = 1 << 5;

/// Grid pattern kinds for [`GridUniform::spacing_lod`]`[2]`.
pub const GRID_PATTERN_DOTS: f32 = 0.0;
pub const GRID_PATTERN_CROSS: f32 = 1.0;
pub const GRID_PATTERN_LINES: f32 = 2.0;

/// Packs straight-alpha sRGB `Color32` bytes verbatim into little-endian `RGBA8` (`u32`).
#[inline]
pub const fn pack_graph_rgba8(color: Color32) -> u32 {
    let [r, g, b, a] = color.to_rgba();
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16) | ((a as u32) << 24)
}

/// Unpacks a little-endian `RGBA8` `u32` back into `Color32`.
#[inline]
pub const fn unpack_graph_rgba8(packed: u32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        (packed & 0xFF) as u8,
        ((packed >> 8) & 0xFF) as u8,
        ((packed >> 16) & 0xFF) as u8,
        ((packed >> 24) & 0xFF) as u8,
    )
}

/// Compact 64-byte (`4 × 16B`) GPU instance for one rotated OBB capsule wire segment.
///
/// Consumed by both Sub-pass A (solid core, `depthWrite: true`) and Sub-pass B
/// (AA feather / pulse orb glow, `depthWrite: false`) with zero fragment loops.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct WireSegInstance {
    /// `@0..8`: Segment start point `A` in canvas world space.
    pub a_pos: [f32; 2],
    /// `@8..16`: Segment end point `B` in canvas world space.
    pub b_pos: [f32; 2],
    /// `@16..24`: Normalized cumulative arc-length range `[u0, u1]` in `[0.0, 1.0]`.
    pub u_range: [f32; 2],
    /// `@24..32`: `[half_width_px, depth_z]` (`depth_z ∈ (0.0, 1.0)`, smaller = closer).
    pub width_z: [f32; 2],
    /// `@32..36`: Packed straight sRGB `RGBA8` base wire color.
    pub color_rgba8: u32,
    /// `@36..40`: Packed straight sRGB `RGBA8` pulse orb / highlight color.
    pub glow_color_rgba8: u32,
    /// `@40..48`: `[pulse_u, pulse_strength]` (negative `pulse_u` disables orb).
    pub pulse_params: [f32; 2],
    /// `@48..52`: Bitmask of `WIRE_FLAG_*`.
    pub flags: u32,
    /// `@52..56`: Low 32 bits of opaque `WireKey` for debugging / stable tie-break.
    pub wire_id_lo: u32,
    /// `@56..64`: `[tail_taper_u, opacity_mul]`.
    pub taper_and_alpha: [f32; 2],
}

const _: () = assert!(core::mem::size_of::<WireSegInstance>() == 64);
const _: () = assert!(core::mem::size_of::<WireSegInstance>() % 16 == 0);
const _: () = assert!(core::mem::align_of::<WireSegInstance>() == 4);

/// 16B-aligned GPU theme uniform for wire rendering (`80 bytes = 5 × 16B`).
///
/// Switching light/dark themes or wire style tokens updates ONLY this uniform buffer
/// with zero wire segment buffer rebuilds.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct WireThemeUniform {
    /// `@0..16`: Linear RGBA default wire tint.
    pub default_color: [f32; 4],
    /// `@16..32`: Linear RGBA selected wire highlight color.
    pub selected_color: [f32; 4],
    /// `@32..48`: Linear RGBA error wire highlight color.
    pub error_color: [f32; 4],
    /// `@48..64`: `[width_scale, feather_sigma_px, orb_radius_px, orb_tail_length]`.
    pub metrics: [f32; 4],
    /// `@64..80`: `[curve_tension, exec_width_mul, is_light_theme, time_sec]`.
    pub style_flags: [f32; 4],
}

const _: () = assert!(core::mem::size_of::<WireThemeUniform>() == 80);
const _: () = assert!(core::mem::size_of::<WireThemeUniform>() % 16 == 0);
const _: () = assert!(core::mem::align_of::<WireThemeUniform>() == 4);

impl Default for WireThemeUniform {
    fn default() -> Self {
        Self {
            default_color: [0.56, 0.64, 0.78, 1.0],
            selected_color: [1.0, 0.78, 0.28, 1.0],
            error_color: [0.96, 0.26, 0.28, 1.0],
            metrics: [1.0, 1.15, 7.0, 0.16],
            style_flags: [0.45, 1.45, 0.0, 0.0],
        }
    }
}

/// 16B-aligned shared camera & viewport transform uniform for graph passes (`48 bytes = 3 × 16B`).
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct GraphCameraUniform {
    /// `@0..16`: `[viewport_w_px, viewport_h_px, dpr, zoom]`.
    pub viewport: [f32; 4],
    /// `@16..32`: `[view_origin_x, view_origin_y, stretch_pivot_x, stretch_pivot_y]`.
    pub pan_origin: [f32; 4],
    /// `@32..48`: `[stretch_scale_x, stretch_scale_y, output_srgb_flag, _reserved]`.
    pub stretch_flags: [f32; 4],
}

const _: () = assert!(core::mem::size_of::<GraphCameraUniform>() == 48);
const _: () = assert!(core::mem::size_of::<GraphCameraUniform>() % 16 == 0);
const _: () = assert!(core::mem::align_of::<GraphCameraUniform>() == 4);

impl Default for GraphCameraUniform {
    fn default() -> Self {
        Self {
            viewport: [1280.0, 720.0, 1.0, 1.0],
            pan_origin: [0.0, 0.0, 0.0, 0.0],
            stretch_flags: [1.0, 1.0, 0.0, 0.0],
        }
    }
}

/// Exact 32-byte (`2 × 16B`) GPU instance for single-batch SDF pin rendering.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GraphPinInstance {
    /// `@0..8`: Pin center in canvas world space.
    pub pos: [f32; 2],
    /// `@8..12`: Pin radius in world/logical units at `zoom = 1.0`.
    pub radius: f32,
    /// `@12..16`: Packed straight sRGB `RGBA8` pin fill/accent color.
    pub color_rgba8: u32,
    /// `@16..20`: Shape discriminator (`PIN_SHAPE_*`).
    pub shape_kind: u32,
    /// `@20..24`: Bitmask of `PIN_STATE_*`.
    pub state_flags: u32,
    /// `@24..28`: Early-Z depth (`(0.0, 1.0)`, smaller = closer).
    pub depth_z: f32,
    /// `@28..32`: Packed straight sRGB `RGBA8` ring/outline color.
    pub ring_rgba8: u32,
}

const _: () = assert!(core::mem::size_of::<GraphPinInstance>() == 32);
const _: () = assert!(core::mem::size_of::<GraphPinInstance>() % 16 == 0);
const _: () = assert!(core::mem::align_of::<GraphPinInstance>() == 4);

/// 16B-aligned GPU uniform for the infinite analytic `fwidth` graph background grid (`144 bytes = 9 × 16B`).
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct GridUniform {
    /// `@0..16`: `[viewport_min_x, viewport_min_y, viewport_w_px, viewport_h_px]`.
    pub viewport_min_size: [f32; 4],
    /// `@16..32`: `[view_origin_x, view_origin_y, zoom, dpr]`.
    pub camera: [f32; 4],
    /// `@32..48`: `[base_spacing_world, major_subdivisions, pattern_kind, vignette_strength]`.
    pub spacing_lod: [f32; 4],
    /// `@48..64`: `[minor_opacity, major_opacity, axis_opacity, output_srgb_flag]`.
    pub line_params: [f32; 4],
    /// `@64..80`: Linear RGBA canvas background color.
    pub background_color: [f32; 4],
    /// `@80..96`: Linear RGBA minor grid color.
    pub minor_color: [f32; 4],
    /// `@96..112`: Linear RGBA major grid color.
    pub major_color: [f32; 4],
    /// `@112..128`: Linear RGBA origin X axis color.
    pub axis_x_color: [f32; 4],
    /// `@128..144`: Linear RGBA origin Y axis color.
    pub axis_y_color: [f32; 4],
}

const _: () = assert!(core::mem::size_of::<GridUniform>() == 144);
const _: () = assert!(core::mem::size_of::<GridUniform>() % 16 == 0);
const _: () = assert!(core::mem::align_of::<GridUniform>() == 4);

impl Default for GridUniform {
    fn default() -> Self {
        Self {
            viewport_min_size: [0.0, 0.0, 1280.0, 720.0],
            camera: [0.0, 0.0, 1.0, 1.0],
            spacing_lod: [24.0, 5.0, GRID_PATTERN_DOTS, 0.14],
            line_params: [0.42, 0.72, 0.35, 0.0],
            background_color: [0.055, 0.068, 0.088, 1.0],
            minor_color: [0.18, 0.22, 0.29, 1.0],
            major_color: [0.29, 0.35, 0.44, 1.0],
            axis_x_color: [0.78, 0.28, 0.30, 1.0],
            axis_y_color: [0.24, 0.72, 0.44, 1.0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::bytes_of;

    #[test]
    fn gpu_pod_sizes_and_alignment() {
        assert_eq!(core::mem::size_of::<WireSegInstance>(), 64);
        assert_eq!(core::mem::size_of::<WireThemeUniform>(), 80);
        assert_eq!(core::mem::size_of::<GraphCameraUniform>(), 48);
        assert_eq!(core::mem::size_of::<GraphPinInstance>(), 32);
        assert_eq!(core::mem::size_of::<GridUniform>(), 144);

        assert_eq!(bytes_of(&WireSegInstance::default()).len(), 64);
        assert_eq!(bytes_of(&WireThemeUniform::default()).len(), 80);
        assert_eq!(bytes_of(&GraphCameraUniform::default()).len(), 48);
        assert_eq!(bytes_of(&GraphPinInstance::default()).len(), 32);
        assert_eq!(bytes_of(&GridUniform::default()).len(), 144);
    }

    #[test]
    fn rgba8_pack_roundtrip() {
        let color = Color32::from_rgba_unmultiplied(17, 134, 242, 200);
        let packed = pack_graph_rgba8(color);
        assert_eq!(unpack_graph_rgba8(packed), color);
    }
}
