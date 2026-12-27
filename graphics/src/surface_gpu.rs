//! Single-pass instanced `Surface` GPU data structures.
//!
//! Strictly 16-byte aligned `#[repr(C)]` layouts matching `surface.wgsl`
//! (`SurfaceGlobals`: 32B, `SurfaceInstance`: 240B = 15 × `[f32; 4]`).

use bytemuck::{Pod, Zeroable};

/// Global per-pass uniform for the instanced `Surface` pipeline (32 bytes = 2 × 16B).
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SurfaceGlobals {
    /// `@0`: `(viewport_w_px, viewport_h_px, dpr, time_sec)`.
    pub viewport: [f32; 4],
    /// `@16`: `(premultiplied_alpha_flag, reduced_motion_flag, translation_x_px, translation_y_px)`.
    pub flags: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<SurfaceGlobals>() == 32);
const _: () = assert!(std::mem::size_of::<SurfaceGlobals>() % 16 == 0);

/// One instanced `Surface` primitive submitted via `VertexStepMode::Instance` (240 bytes = 15 × 16B).
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SurfaceInstance {
    /// `@0`: `(center_x_px, center_y_px, half_w_px, half_h_px)` — includes spring scale.
    pub rect: [f32; 4],
    /// `@16`: `(tl, tr, br, bl)` — independent corner radii (px).
    pub corner_radii: [f32; 4],
    /// `@32`: `(squircle, stroke_width, stroke_align [0=Inside,1=Center,2=Outside], legacy_shadow_mode)`.
    pub shape_cfg: [f32; 4],
    /// `@48`: fill RGBA.
    pub fill_color: [f32; 4],
    /// `@64`: stroke RGBA.
    pub stroke_color: [f32; 4],
    /// `@80`: `(inner_intensity, inner_spread_px, light_angle_rad, warmth)`.
    pub inner_spec: [f32; 4],
    /// `@96`: `(glow_r, glow_g, glow_b, glow_intensity)`.
    pub outer_glow: [f32; 4],
    /// `@112`: `(glow_radius_px, hairline_strength, grad_stroke_strength, glass_frost)`.
    pub edge_cfg: [f32; 4],
    /// `@128`: `(shadow_offset_x, shadow_offset_y, blur_radius, strength)`.
    pub shadow_offset: [f32; 4],
    /// `@144`: `(ambient_tint_mix, fill_grad_strength, dither_strength, _pad0)`.
    pub surface_fx: [f32; 4],
    /// `@160`: `(ambient_r, ambient_g, ambient_b, is_light_theme)`.
    pub bg_ambient: [f32; 4],
    /// `@176`: `(concentric_enabled, padding_px, inner_scale_hint, opacity_mul)`.
    pub concentric_cfg: [f32; 4],
    /// `@192`: `(pointer_local_x_px, pointer_local_y_px, pointer_mix, hover_boost)`.
    pub pointer_cfg: [f32; 4],
    /// `@208`: `(focus_r, focus_g, focus_b, focus_ring_alpha)`.
    pub focus_ring_cfg: [f32; 4],
    /// `@224`: `(focus_gap_px, focus_width_px, _pad1, _pad2)`.
    pub focus_ring_geom: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<SurfaceInstance>() == 240);
const _: () = assert!(std::mem::size_of::<SurfaceInstance>() % 16 == 0);
const _: () = assert!(std::mem::align_of::<SurfaceInstance>() % 4 == 0);

/// Optional single-instance uniform compatibility alias (240 bytes).
pub type SurfaceUniforms = SurfaceInstance;

impl SurfaceInstance {
    /// Computes the outward pixel margin matching `surface.wgsl::vs_main`.
    pub fn expansion_margin(&self) -> f32 {
        let shadow_len = (self.shadow_offset[0] * self.shadow_offset[0]
            + self.shadow_offset[1] * self.shadow_offset[1])
            .sqrt();
        let shadow_pad = shadow_len + self.shadow_offset[2] * 3.0 + 18.0;
        let glow_pad = if self.outer_glow[3] > 0.005 {
            self.edge_cfg[0] * 2.6 + 8.0
        } else {
            0.0
        };
        let stroke_out_pad = if self.shape_cfg[2] > 0.5 {
            self.shape_cfg[1]
        } else {
            0.0
        } + 4.0;
        let focus_pad = if self.focus_ring_cfg[3] > 0.01 {
            self.focus_ring_geom[0] + self.focus_ring_geom[1] + 12.0
        } else {
            0.0
        };
        shadow_pad.max(glow_pad).max(stroke_out_pad.max(focus_pad))
    }

    /// Translates the instance center in logical pixels (used by ScrollView / retained translation).
    pub fn translate(&mut self, delta_x: f32, delta_y: f32) {
        self.rect[0] += delta_x;
        self.rect[1] += delta_y;
    }
}

/// Optional scissor clip rect paired with each [`SurfaceInstance`] in [`crate::UiMesh`]
/// so `Surface` respects `ScrollView` / panel clipping without bloating the 240B GPU struct.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct SurfaceDrawEntry {
    pub instance: SurfaceInstance,
    /// Optional logical-pixel clip rectangle `(min_x, min_y, max_x, max_y)`.
    pub clip_rect: Option<[f32; 4]>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_gpu_layouts_are_strictly_aligned() {
        assert_eq!(std::mem::size_of::<SurfaceGlobals>(), 32);
        assert_eq!(std::mem::size_of::<SurfaceInstance>(), 240);
        assert_eq!(std::mem::size_of::<SurfaceGlobals>() % 16, 0);
        assert_eq!(std::mem::size_of::<SurfaceInstance>() % 16, 0);
        assert_eq!(std::mem::align_of::<SurfaceInstance>() % 4, 0);
        assert_eq!(bytemuck::bytes_of(&SurfaceGlobals::zeroed()).len(), 32);
        assert_eq!(bytemuck::bytes_of(&SurfaceInstance::zeroed()).len(), 240);
    }
}
