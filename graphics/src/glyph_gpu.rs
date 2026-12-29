//! Compact 32-byte instanced glyph GPU payload (`GlyphInstanceCompact`) and shared clip table.
//!
//! Replaces 4 × `GpuVertex` (304B) + 6 × `u32` (24B) = 328B per glyph with a single 32B
//! storage-buffer instance (-90.2% GPU upload bandwidth) while preserving exact sRGB color,
//! premultiplied alpha output, rounded-rect clipping, `stem_darkening`, and gamma exponent.

use bytemuck::{Pod, Zeroable};
use math::Color32;

use crate::paint::GlyphQuad;
use crate::surface_gpu::{pack_f16x2, unpack_f16x2};

/// Default glyph coverage gamma exponent matching `ui.wgsl` (`pow(coverage, 0.72)`).
pub const DEFAULT_GLYPH_GAMMA_EXP: f32 = 0.72;

/// Fixed-point scale for `gamma_exp` (`u16` in `0.0..4.0`, step `1/16384 ≈ 6.1e-5`).
pub const GLYPH_GAMMA_SCALE: f32 = 16384.0;

/// Fixed-point scale for `px_range` (`u16` u8.8 in `0.0..255.996`).
pub const GLYPH_PX_RANGE_SCALE: f32 = 256.0;

/// Glyph rendering mode stored in `sdf_params[7:0]`.
pub const GLYPH_MODE_ALPHA8: u8 = 0;
pub const GLYPH_MODE_SDF: u8 = 1;
pub const GLYPH_MODE_MSDF: u8 = 2;

/// Packs two normalized `[0.0, 1.0]` floats into WGSL `unpack2x16unorm`-compatible `u32`.
#[inline]
pub fn pack_unorm16x2(a: f32, b: f32) -> u32 {
    let lo = (a.clamp(0.0, 1.0) * 65535.0).round() as u32;
    let hi = (b.clamp(0.0, 1.0) * 65535.0).round() as u32;
    (lo & 0xFFFF) | ((hi & 0xFFFF) << 16)
}

/// Unpacks a WGSL `unpack2x16unorm`-compatible `u32` into `[a, b]` in `[0.0, 1.0]`.
#[inline]
pub fn unpack_unorm16x2(packed: u32) -> [f32; 2] {
    [
        (packed & 0xFFFF) as f32 / 65535.0,
        ((packed >> 16) & 0xFFFF) as f32 / 65535.0,
    ]
}

/// Packs straight-alpha sRGB `Color32` bytes verbatim into little-endian `RGBA8` (`u32`).
///
/// The shader unpacks via `unpack4x8unorm`, linearizes RGB (`srgb_to_linear`), and applies
/// premultiplied alpha output — preserving exact 8-bit sRGB precision with zero linear banding.
#[inline]
pub fn pack_glyph_color_rgba8(color: Color32) -> u32 {
    let [r, g, b, a] = color.to_rgba();
    u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16) | (u32::from(a) << 24)
}

/// Unpacks a little-endian `RGBA8` `u32` back into `Color32`.
#[inline]
pub fn unpack_glyph_color_rgba8(packed: u32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        (packed & 0xFF) as u8,
        ((packed >> 8) & 0xFF) as u8,
        ((packed >> 16) & 0xFF) as u8,
        ((packed >> 24) & 0xFF) as u8,
    )
}

/// Packs `(mode, stem_darkening, px_range)` into `sdf_params: u32`:
/// - bits `0..8`: `mode` (`0` = R8Unorm grayscale, `1` = SDF, `2` = MSDF)
/// - bits `8..16`: `stem_darkening` (`0..=255` -> `0.0..=1.0`, matching `StemDarkeningConfig::strength`)
/// - bits `16..32`: `px_range` (`u8.8` fixed-point -> `0.0..=255.996`)
#[inline]
pub fn pack_glyph_sdf_params(mode: u8, stem_darkening: f32, px_range: f32) -> u32 {
    let stem_u8 = (stem_darkening.clamp(0.0, 1.0) * 255.0).round() as u32;
    let px_u16 = (px_range.clamp(0.0, 255.996) * GLYPH_PX_RANGE_SCALE)
        .round()
        .min(65535.0) as u32;
    u32::from(mode) | ((stem_u8 & 0xFF) << 8) | ((px_u16 & 0xFFFF) << 16)
}

/// Unpacks `sdf_params: u32` into `(mode, stem_darkening, px_range)`.
#[inline]
pub fn unpack_glyph_sdf_params(packed: u32) -> (u8, f32, f32) {
    let mode = (packed & 0xFF) as u8;
    let stem = ((packed >> 8) & 0xFF) as f32 / 255.0;
    let px_range = ((packed >> 16) & 0xFFFF) as f32 / GLYPH_PX_RANGE_SCALE;
    (mode, stem, px_range)
}

/// Packs `(clip_idx, gamma_exp)` into `clip_and_gamma: u32`:
/// - bits `0..16`: `clip_idx` (`u16` index into the shared per-frame `GlyphClipRect` table)
/// - bits `16..32`: `gamma_exp` (`u4.12` fixed-point in `0.0..4.0`, default `0.72`)
#[inline]
pub fn pack_glyph_clip_and_gamma(clip_idx: u16, gamma_exp: f32) -> u32 {
    let gamma_u16 = (gamma_exp.clamp(0.0, 3.9999) * GLYPH_GAMMA_SCALE)
        .round()
        .min(65535.0) as u32;
    u32::from(clip_idx) | ((gamma_u16 & 0xFFFF) << 16)
}

/// Unpacks `clip_and_gamma: u32` into `(clip_idx, gamma_exp)`.
#[inline]
pub fn unpack_glyph_clip_and_gamma(packed: u32) -> (u16, f32) {
    let clip_idx = (packed & 0xFFFF) as u16;
    let gamma_exp = ((packed >> 16) & 0xFFFF) as f32 / GLYPH_GAMMA_SCALE;
    (clip_idx, gamma_exp)
}

/// Shared per-frame clip-rect entry referenced by `GlyphInstanceCompact::clip_idx()`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GlyphClipRect {
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub radius: f32,
    pub transform_id: u32,
    pub _pad: [u32; 2],
}

const _: () = assert!(core::mem::size_of::<GlyphClipRect>() == 32);
const _: () = assert!(core::mem::align_of::<GlyphClipRect>() == 4);

impl GlyphClipRect {
    #[inline]
    pub fn new(min: [f32; 2], max: [f32; 2], radius: f32) -> Self {
        Self::with_transform(min, max, radius, 0)
    }

    #[inline]
    pub fn with_transform(min: [f32; 2], max: [f32; 2], radius: f32, transform_id: u32) -> Self {
        Self {
            min,
            max,
            radius,
            transform_id,
            _pad: [0; 2],
        }
    }

    #[inline]
    pub fn unclipped() -> Self {
        Self::new([-1.0e9, -1.0e9], [1.0e9, 1.0e9], 0.0)
    }

    #[inline]
    pub fn bit_eq(&self, other: &Self) -> bool {
        self.min[0].to_bits() == other.min[0].to_bits()
            && self.min[1].to_bits() == other.min[1].to_bits()
            && self.max[0].to_bits() == other.max[0].to_bits()
            && self.max[1].to_bits() == other.max[1].to_bits()
            && self.radius.to_bits() == other.radius.to_bits()
            && self.transform_id == other.transform_id
    }
}

/// Compact 32-byte instanced glyph submission record.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GlyphInstanceCompact {
    pub pos_x: f32,          // 4B  @0
    pub pos_y: f32,          // 4B  @4
    pub size_wh: u32,        // 4B  @8   f16x2 打包 (w, h)
    pub uv_min: u32,         // 4B  @12  unorm16x2 打包 (u0, v0)
    pub uv_max: u32,         // 4B  @16  unorm16x2 打包 (u1, v1)
    pub color_rgba8: u32,    // 4B  @20  RGBA8 颜色
    pub sdf_params: u32,     // 4B  @24  mode + stem_darkening + px_range
    pub clip_and_gamma: u32, // 4B  @28  clip_idx(共享裁剪表) + gamma_exp
}

const _: () = assert!(core::mem::size_of::<GlyphInstanceCompact>() == 32);
const _: () = assert!(core::mem::align_of::<GlyphInstanceCompact>() == 4);

/// Computes a polarity-aware coverage gamma exponent from sRGB text color luminance.
///
/// Linear-space alpha blending makes dark text on light backgrounds appear thin
/// (`gamma < 1.0` lifts coverage) while making light text on dark backgrounds appear
/// thick/bloomed (`gamma > 1.0` tightens AA edges for crisp small-text legibility).
#[inline]
pub fn polarity_aware_glyph_gamma(color: Color32) -> f32 {
    let [r, g, b, _] = color.to_rgba();
    let luma = (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)) / 255.0;
    let t = ((luma - 0.20) / 0.60).clamp(0.0, 1.0);
    let smooth = t * t * (3.0 - 2.0 * t);
    0.74 + (1.18 - 0.74) * smooth
}

impl GlyphInstanceCompact {
    /// Packs a `GlyphQuad` into a 32-byte `GlyphInstanceCompact` using default R8Unorm mode
    /// (`stem_darkening = 0.0` because CPU rasterization already applies calibrated stem darkening,
    /// and polarity-aware `gamma_exp` from text luminance).
    #[inline]
    pub fn from_quad(quad: &GlyphQuad, clip_idx: u16) -> Self {
        Self::from_quad_with_params(
            quad,
            clip_idx,
            GLYPH_MODE_ALPHA8,
            0.0,
            0.0,
            polarity_aware_glyph_gamma(quad.color),
        )
    }

    /// Packs a `GlyphQuad` with explicit SDF / stem_darkening / gamma parameters.
    #[inline]
    pub fn from_quad_with_params(
        quad: &GlyphQuad,
        clip_idx: u16,
        mode: u8,
        stem_darkening: f32,
        px_range: f32,
        gamma_exp: f32,
    ) -> Self {
        let w = (quad.max.x - quad.min.x).max(0.0);
        let h = (quad.max.y - quad.min.y).max(0.0);
        Self {
            pos_x: quad.min.x,
            pos_y: quad.min.y,
            size_wh: pack_f16x2(w, h),
            uv_min: pack_unorm16x2(quad.uv_min.x, quad.uv_min.y),
            uv_max: pack_unorm16x2(quad.uv_max.x, quad.uv_max.y),
            color_rgba8: pack_glyph_color_rgba8(quad.color),
            sdf_params: pack_glyph_sdf_params(mode, stem_darkening, px_range),
            clip_and_gamma: pack_glyph_clip_and_gamma(clip_idx, gamma_exp),
        }
    }

    #[inline]
    pub fn size_wh_f32(&self) -> [f32; 2] {
        unpack_f16x2(self.size_wh)
    }

    #[inline]
    pub fn uv_min_f32(&self) -> [f32; 2] {
        unpack_unorm16x2(self.uv_min)
    }

    #[inline]
    pub fn uv_max_f32(&self) -> [f32; 2] {
        unpack_unorm16x2(self.uv_max)
    }

    #[inline]
    pub fn color(&self) -> Color32 {
        unpack_glyph_color_rgba8(self.color_rgba8)
    }

    #[inline]
    pub fn sdf_params_unpacked(&self) -> (u8, f32, f32) {
        unpack_glyph_sdf_params(self.sdf_params)
    }

    #[inline]
    pub fn clip_idx(&self) -> u16 {
        (self.clip_and_gamma & 0xFFFF) as u16
    }

    #[inline]
    pub fn gamma_exp(&self) -> f32 {
        unpack_glyph_clip_and_gamma(self.clip_and_gamma).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use math::Vec2;

    #[test]
    fn glyph_instance_compact_layout_and_roundtrip() {
        assert_eq!(core::mem::size_of::<GlyphInstanceCompact>(), 32);
        assert_eq!(core::mem::align_of::<GlyphInstanceCompact>(), 4);
        assert_eq!(core::mem::offset_of!(GlyphInstanceCompact, pos_x), 0);
        assert_eq!(core::mem::offset_of!(GlyphInstanceCompact, pos_y), 4);
        assert_eq!(core::mem::offset_of!(GlyphInstanceCompact, size_wh), 8);
        assert_eq!(core::mem::offset_of!(GlyphInstanceCompact, uv_min), 12);
        assert_eq!(core::mem::offset_of!(GlyphInstanceCompact, uv_max), 16);
        assert_eq!(core::mem::offset_of!(GlyphInstanceCompact, color_rgba8), 20);
        assert_eq!(core::mem::offset_of!(GlyphInstanceCompact, sdf_params), 24);
        assert_eq!(
            core::mem::offset_of!(GlyphInstanceCompact, clip_and_gamma),
            28
        );

        let quad = GlyphQuad {
            min: Vec2::new(123.5, 456.25),
            max: Vec2::new(137.5, 472.25),
            uv_min: Vec2::new(0.125, 0.25),
            uv_max: Vec2::new(0.1875, 0.3125),
            color: Color32::from_rgba_unmultiplied(210, 145, 88, 240),
            clip_min: Vec2::new(10.0, 20.0),
            clip_max: Vec2::new(500.0, 400.0),
            clip_radius: 6.0,
        };
        let inst = GlyphInstanceCompact::from_quad_with_params(
            &quad,
            42,
            GLYPH_MODE_ALPHA8,
            0.14,
            4.0,
            DEFAULT_GLYPH_GAMMA_EXP,
        );
        assert_eq!(inst.pos_x, 123.5);
        assert_eq!(inst.pos_y, 456.25);
        let [w, h] = inst.size_wh_f32();
        assert!((w - 14.0).abs() < 1e-3);
        assert!((h - 16.0).abs() < 1e-3);
        let [u0, v0] = inst.uv_min_f32();
        let [u1, v1] = inst.uv_max_f32();
        assert!((u0 - 0.125).abs() < 1e-4);
        assert!((v0 - 0.25).abs() < 1e-4);
        assert!((u1 - 0.1875).abs() < 1e-4);
        assert!((v1 - 0.3125).abs() < 1e-4);
        assert_eq!(inst.color(), quad.color);
        let (mode, stem, px_range) = inst.sdf_params_unpacked();
        assert_eq!(mode, GLYPH_MODE_ALPHA8);
        assert!((stem - 0.14).abs() < 0.005);
        assert!((px_range - 4.0).abs() < 0.005);
        assert_eq!(inst.clip_idx(), 42);
        assert!((inst.gamma_exp() - 0.72).abs() < 1e-4);
    }

    #[test]
    fn polarity_aware_glyph_gamma_calibrates_dark_vs_light_text() {
        let dark_text = Color32::from_rgb(15, 23, 42);
        let light_text = Color32::from_rgb(226, 232, 240);
        let mid_text = Color32::from_rgb(148, 163, 184);

        let g_dark = polarity_aware_glyph_gamma(dark_text);
        let g_light = polarity_aware_glyph_gamma(light_text);
        let g_mid = polarity_aware_glyph_gamma(mid_text);

        assert!((g_dark - 0.74).abs() < 1e-4, "dark text gamma={g_dark}");
        assert!((g_light - 1.18).abs() < 1e-4, "light text gamma={g_light}");
        assert!(g_mid > g_dark && g_mid < g_light, "mid text gamma={g_mid}");
    }
}
