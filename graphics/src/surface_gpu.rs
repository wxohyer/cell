//! Single-pass instanced `Surface` GPU data structures & 96B Compact / DrawCmd IR.
//!
//! - `SurfaceGlobals`: 32B (`2 × [f32; 4]`) matching `surface.wgsl`.
//! - `SurfaceInstance`: 240B (`15 × [f32; 4]`) full-precision authoring/live instance.
//! - `SurfaceInstanceCompact`: 96B (`6 × 16B`, `#[repr(C, align(16))]`) packed GPU stream
//!   (-60% vertex/storage bandwidth via IEEE-754 `f16x2` + premultiplied `RGBA8` packing).
//! - `SurfaceDrawCmd`: planner IR separating Class A (`Surface`), Class B (`BackdropCapture`/
//!   `BackdropComposite`), and Class C (`BeginFilterLayer`/`EndFilterLayer`/`BorderBeamOverlay`).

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

/// One instanced `Surface` primitive submitted via storage buffer (240 bytes = 15 × 16B).
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SurfaceInstance {
    /// `@0`: `(center_x_px, center_y_px, half_w_px, half_h_px)` — includes spring scale.
    pub rect: [f32; 4],
    /// `@16`: `(tl, tr, br, bl)` — independent corner radii (px).
    pub corner_radii: [f32; 4],
    /// `@32`: `(squircle, stroke_width, stroke_align [0=Inside,1=Center,2=Outside,3=InsideWithOuterCornerMask], legacy_shadow_mode)`.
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
    /// `@144`: `(ambient_tint_mix, fill_grad_strength, dither_strength, soft_ui_highlight_strength)`.
    pub surface_fx: [f32; 4],
    /// `@160`: `(ambient_r, ambient_g, ambient_b, is_light_theme)`.
    pub bg_ambient: [f32; 4],
    /// `@176`: `(concentric_enabled, padding_px, inner_scale_hint, opacity_mul)`.
    pub concentric_cfg: [f32; 4],
    /// `@192`: `(pointer_local_x_px, pointer_local_y_px, pointer_mix, hover_boost)`.
    pub pointer_cfg: [f32; 4],
    /// `@208`: `(focus_r, focus_g, focus_b, focus_ring_alpha)`.
    pub focus_ring_cfg: [f32; 4],
    /// `@224`: `(focus_gap_px, focus_width_px, soft_ui_inset_depth, _pad2)`.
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
        let stroke_align = self.shape_cfg[2].round() as i32;
        let stroke_out_pad = if stroke_align == 1 || stroke_align == 2 {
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

    /// Scales and translates the instance geometry in logical pixels.
    pub fn scale_xy_translate(&mut self, delta_x: f32, delta_y: f32, scale_x: f32, scale_y: f32) {
        self.rect[0] = self.rect[0] * scale_x + delta_x;
        self.rect[1] = self.rect[1] * scale_y + delta_y;
        self.rect[2] *= scale_x;
        self.rect[3] *= scale_y;
        let avg_scale = (scale_x + scale_y) * 0.5;
        for r in &mut self.corner_radii {
            *r *= avg_scale;
        }
        self.shape_cfg[1] *= avg_scale;
        self.shadow_offset[0] *= scale_x;
        self.shadow_offset[1] *= scale_y;
        self.shadow_offset[2] *= avg_scale;
        self.edge_cfg[0] *= avg_scale;
        self.inner_spec[1] *= avg_scale;
        self.pointer_cfg[0] *= scale_x;
        self.pointer_cfg[1] *= scale_y;
        self.concentric_cfg[1] *= avg_scale;
        self.focus_ring_geom[0] *= avg_scale;
        self.focus_ring_geom[1] *= avg_scale;
    }

    /// Enables outer-corner spandrel mask mode (`shape_cfg[2] == 3`): leaves the rounded
    /// interior transparent for child widgets, fills the 4 outer corner spandrels inside the
    /// bounding rect with `backdrop_rgba`, and composites the inside-aligned stroke on top.
    #[inline]
    pub fn with_outer_corner_mask(mut self, backdrop_rgba: [f32; 4]) -> Self {
        self.fill_color = backdrop_rgba;
        self.shape_cfg[2] = f32::from(SurfaceInstanceCompact::STROKE_ALIGN_INSIDE_OUTER_MASK);
        self
    }

    /// Returns whether this instance uses outer-corner spandrel mask mode (`shape_cfg[2] == 3`).
    #[inline]
    pub fn is_outer_corner_mask(&self) -> bool {
        self.shape_cfg[2].round() as i32
            == i32::from(SurfaceInstanceCompact::STROKE_ALIGN_INSIDE_OUTER_MASK)
    }

    /// Packs this 240B instance into a 96B [`SurfaceInstanceCompact`] (-60% bandwidth).
    pub fn to_compact(&self, clip_idx: u16) -> SurfaceInstanceCompact {
        SurfaceInstanceCompact::from_instance(self, clip_idx)
    }
}

/// Pure-Rust IEEE-754 binary32 -> binary16 conversion (round-to-nearest-even, zero external deps).
#[inline]
pub fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let mant = bits & 0x007F_FFFF;

    if exp == 0xFF {
        // Inf or NaN
        return if mant == 0 {
            sign | 0x7C00
        } else {
            sign | 0x7C00 | ((mant >> 13) as u16).max(1)
        };
    }

    let half_exp = exp - 127 + 15;
    if half_exp >= 31 {
        // Overflow -> clamp to max finite f16 (65504.0) to avoid NaN/Inf in shaders
        return sign | 0x7BFF;
    }
    if half_exp <= 0 {
        if half_exp < -10 {
            return sign;
        }
        // Subnormal
        let full_mant = (mant | 0x0080_0000) >> (1 - half_exp);
        let rounded = (full_mant + 0x0000_1000) >> 13;
        return sign | (rounded as u16);
    }

    let rounded_mant = mant + 0x0000_1000;
    if (rounded_mant & 0x0080_0000) != 0 {
        // Mantissa overflowed into exponent
        let next_exp = half_exp + 1;
        if next_exp >= 31 {
            return sign | 0x7BFF;
        }
        return sign | ((next_exp as u16) << 10);
    }
    sign | ((half_exp as u16) << 10) | ((rounded_mant >> 13) as u16)
}

/// Pure-Rust IEEE-754 binary16 -> binary32 conversion (for CPU-side decode / roundtrip tests).
#[inline]
pub fn f16_to_f32(half: u16) -> f32 {
    let sign = ((half & 0x8000) as u32) << 16;
    let exp = ((half >> 10) & 0x1F) as u32;
    let mant = (half & 0x03FF) as u32;

    let bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            // Subnormal
            let mut m = mant;
            let mut e: i32 = -14;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03FF;
            sign | (((e + 127) as u32) << 23) | (m << 13)
        }
    } else if exp == 31 {
        sign | 0x7F80_0000 | (mant << 13)
    } else {
        sign | ((exp + 112) << 23) | (mant << 13)
    };
    f32::from_bits(bits)
}

/// Packs two `f32` values into WGSL `pack2x16float`-compatible `u32` (`a` in low 16 bits, `b` in high 16 bits).
#[inline]
pub fn pack_f16x2(a: f32, b: f32) -> u32 {
    (f32_to_f16(a) as u32) | ((f32_to_f16(b) as u32) << 16)
}

/// Unpacks a WGSL `unpack2x16float`-compatible `u32` into `[a, b]`.
#[inline]
pub fn unpack_f16x2(packed: u32) -> [f32; 2] {
    [
        f16_to_f32((packed & 0xFFFF) as u16),
        f16_to_f32(((packed >> 16) & 0xFFFF) as u16),
    ]
}

/// Packs straight-alpha `[r, g, b, a]` in `0..=1` into premultiplied `RGBA8` (`u32`, little-endian R in low byte).
#[inline]
pub fn pack_rgba8_premul(rgba: [f32; 4]) -> u32 {
    let a = rgba[3].clamp(0.0, 1.0);
    let r = (rgba[0].clamp(0.0, 1.0) * a * 255.0).round() as u32;
    let g = (rgba[1].clamp(0.0, 1.0) * a * 255.0).round() as u32;
    let b = (rgba[2].clamp(0.0, 1.0) * a * 255.0).round() as u32;
    let au = (a * 255.0).round() as u32;
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((au & 0xFF) << 24)
}

/// Packs unorm `[x, y, z, w]` in `0..=1` into `RGBA8` without premultiplication.
#[inline]
pub fn pack_rgba8_unorm(xyzw: [f32; 4]) -> u32 {
    let x = (xyzw[0].clamp(0.0, 1.0) * 255.0).round() as u32;
    let y = (xyzw[1].clamp(0.0, 1.0) * 255.0).round() as u32;
    let z = (xyzw[2].clamp(0.0, 1.0) * 255.0).round() as u32;
    let w = (xyzw[3].clamp(0.0, 1.0) * 255.0).round() as u32;
    (x & 0xFF) | ((y & 0xFF) << 8) | ((z & 0xFF) << 16) | ((w & 0xFF) << 24)
}

/// Compact 96-byte (`6 × 16B`) GPU instance for high-density `Surface` batching (-60% bandwidth vs 240B).
///
/// Layout invariants:
/// - `rect` stays full `f32` (`@0..16`) so 4K/8K Retina viewports never suffer `f16` sub-pixel jitter.
/// - `clip_idx` (`u16`) indexes a shared per-pass clip-rect table so Surfaces inside different
///   scroll containers can remain in a single instanced draw call without scissor-split breaks.
/// - `flags` bitmask in `radii_squircle_clip[3] >> 16`:
///   - bit 0..1: `stroke_align` (`0 = Inside`, `1 = Center`, `2 = Outside`, `3 = Inside + OuterCornerMask`)
///   - bit 2: `legacy_shadow_mode`
///   - bit 3: `is_light_theme`
///   - bit 4: `concentric_enabled`
///   - bit 5..10 (6 bits): `concentric_padding` quantized integer px (`0..=63`)
///   - bit 11..15 (5 bits): `dither_strength` quantized (`0..=31` -> `0.0..=0.04`)
#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SurfaceInstanceCompact {
    /// `@0..16`: `(center_x_px, center_y_px, half_w_px, half_h_px)` in full `f32`.
    pub rect: [f32; 4],
    /// `@16..32`: `[f16x2(tl, tr), f16x2(br, bl), f16x2(squircle, stroke_w), clip_idx | (flags << 16)]`.
    pub radii_squircle_clip: [u32; 4],
    /// `@32..48`: `[fill_rgba8_premul, stroke_rgba8_premul, glow_rgba8_unorm, focus_rgba8_unorm]`.
    pub colors_packed: [u32; 4],
    /// `@48..64`: `[f16x2(sh_off_x, sh_off_y), f16x2(sh_blur, sh_str), f16x2(glow_rad, hairline_str), f16x2(soft_highlight, inset_depth)]`.
    pub shadow_glow_packed: [u32; 4],
    /// `@64..80`: `[f16x2(inner_int, inner_spread), f16x2(inner_angle, inner_warm), f16x2(fill_grad, glass_frost), f16x2(amb_tint_mix, opacity_mul)]`.
    pub spec_fx_packed: [u32; 4],
    /// `@80..96`: `[f16x2(ptr_x, ptr_y), f16x2(ptr_mix, hover_boost), f16x2(focus_gap, focus_w), rgba8(ambient_r, ambient_g, ambient_b, grad_stroke_str)]`.
    pub pointer_focus_packed: [u32; 4],
}

const _: () = assert!(std::mem::size_of::<SurfaceInstanceCompact>() == 96);
const _: () = assert!(std::mem::align_of::<SurfaceInstanceCompact>() == 16);

impl SurfaceInstanceCompact {
    pub const STROKE_ALIGN_INSIDE_OUTER_MASK: u16 = 3;
    pub const FLAG_LEGACY_SHADOW: u16 = 1 << 2;
    pub const FLAG_LIGHT_THEME: u16 = 1 << 3;
    pub const FLAG_CONCENTRIC: u16 = 1 << 4;
    pub const FLAG_CONC_PAD_SHIFT: u16 = 5;
    pub const FLAG_CONC_PAD_MASK: u16 = 0x3F;
    pub const FLAG_DITHER_SHIFT: u16 = 11;
    pub const FLAG_DITHER_MASK: u16 = 0x1F;
    pub const MAX_DITHER_STRENGTH: f32 = 0.04;

    /// Compacts a 240B [`SurfaceInstance`] into 96B with an explicit `clip_idx` (`0` = unclipped).
    pub fn from_instance(inst: &SurfaceInstance, clip_idx: u16) -> Self {
        let stroke_align_bits = (inst.shape_cfg[2].round().clamp(0.0, 3.0) as u16) & 0x03;
        let mut flags = stroke_align_bits;
        if inst.shape_cfg[3] > 0.5 {
            flags |= Self::FLAG_LEGACY_SHADOW;
        }
        if inst.bg_ambient[3] > 0.5 {
            flags |= Self::FLAG_LIGHT_THEME;
        }
        if inst.concentric_cfg[0] > 0.5 {
            flags |= Self::FLAG_CONCENTRIC;
        }
        let conc_pad_q =
            (inst.concentric_cfg[1].round().clamp(0.0, 63.0) as u16) & Self::FLAG_CONC_PAD_MASK;
        let dither_q = (((inst.surface_fx[2].clamp(0.0, Self::MAX_DITHER_STRENGTH)
            / Self::MAX_DITHER_STRENGTH)
            * 31.0)
            .round() as u16)
            & Self::FLAG_DITHER_MASK;
        flags |= conc_pad_q << Self::FLAG_CONC_PAD_SHIFT;
        flags |= dither_q << Self::FLAG_DITHER_SHIFT;

        Self {
            rect: inst.rect,
            radii_squircle_clip: [
                pack_f16x2(inst.corner_radii[0], inst.corner_radii[1]),
                pack_f16x2(inst.corner_radii[2], inst.corner_radii[3]),
                pack_f16x2(inst.shape_cfg[0], inst.shape_cfg[1]),
                (clip_idx as u32) | ((flags as u32) << 16),
            ],
            colors_packed: [
                pack_rgba8_premul(inst.fill_color),
                pack_rgba8_premul(inst.stroke_color),
                pack_rgba8_unorm([
                    inst.outer_glow[0],
                    inst.outer_glow[1],
                    inst.outer_glow[2],
                    (inst.outer_glow[3] / 1.5).clamp(0.0, 1.0),
                ]),
                pack_rgba8_unorm(inst.focus_ring_cfg),
            ],
            shadow_glow_packed: [
                pack_f16x2(inst.shadow_offset[0], inst.shadow_offset[1]),
                pack_f16x2(inst.shadow_offset[2], inst.shadow_offset[3]),
                pack_f16x2(inst.edge_cfg[0], inst.edge_cfg[1]),
                pack_f16x2(inst.surface_fx[3], inst.focus_ring_geom[2]),
            ],
            spec_fx_packed: [
                pack_f16x2(inst.inner_spec[0], inst.inner_spec[1]),
                pack_f16x2(inst.inner_spec[2], inst.inner_spec[3]),
                pack_f16x2(inst.surface_fx[1], inst.edge_cfg[3]),
                pack_f16x2(inst.surface_fx[0], inst.concentric_cfg[3]),
            ],
            pointer_focus_packed: [
                pack_f16x2(inst.pointer_cfg[0], inst.pointer_cfg[1]),
                pack_f16x2(inst.pointer_cfg[2], inst.pointer_cfg[3]),
                pack_f16x2(inst.focus_ring_geom[0], inst.focus_ring_geom[1]),
                pack_rgba8_unorm([
                    inst.bg_ambient[0],
                    inst.bg_ambient[1],
                    inst.bg_ambient[2],
                    inst.edge_cfg[2],
                ]),
            ],
        }
    }

    #[inline]
    pub const fn clip_idx(&self) -> u16 {
        (self.radii_squircle_clip[3] & 0xFFFF) as u16
    }

    #[inline]
    pub const fn flags(&self) -> u16 {
        ((self.radii_squircle_clip[3] >> 16) & 0xFFFF) as u16
    }

    #[inline]
    pub fn concentric_padding_px(&self) -> f32 {
        f32::from((self.flags() >> Self::FLAG_CONC_PAD_SHIFT) & Self::FLAG_CONC_PAD_MASK)
    }

    #[inline]
    pub fn dither_strength(&self) -> f32 {
        f32::from((self.flags() >> Self::FLAG_DITHER_SHIFT) & Self::FLAG_DITHER_MASK)
            * (Self::MAX_DITHER_STRENGTH / 31.0)
    }
}

/// Three-tier render planner IR separating zero-RT Class A surfaces from Class B backdrop and Class C post-fx passes.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum SurfaceDrawCmd {
    /// Class A: Single-pass analytic SDF surface (zero RT switch, instanced batchable).
    Surface {
        instance_index: u32,
        clip_idx: u16,
    },
    /// Class B (phase 1): Capture local backdrop region into shared 1/2 -> 1/4 Dual Kawase pyramid.
    BackdropCapture {
        group_id: u32,
        bounds: [f32; 4],
        max_blur_px: f32,
        need_sharp_src: bool,
    },
    /// Class B (phase 2): Composite backdrop blur or glass refraction base BEFORE sharp children/text.
    BackdropComposite {
        group_id: u32,
        rect: [f32; 4],
        radii: [f32; 4],
        is_glass: bool,
    },
    /// Class C (open): Begin offscreen `FilterLayer` for subtree `LayerBlur` / `GroupOpacity` / custom post-fx.
    BeginFilterLayer {
        layer_id: u32,
        bounds: [f32; 4],
        blur_radius: f32,
        opacity: f32,
    },
    /// Class C (close): Composite offscreen `FilterLayer` back to main pass.
    EndFilterLayer {
        layer_id: u32,
    },
    /// Class C (sparse overlay): Animated border beam rendered in a dedicated sparse overlay batch.
    BorderBeamOverlay {
        rect: [f32; 4],
        radii: [f32; 4],
        color_from_rgba8: u32,
        color_to_rgba8: u32,
        width_px: f32,
        speed_rps: f32,
        tail_ratio: f32,
    },
}

/// Optional scissor clip rect paired with each [`SurfaceInstance`] in [`crate::UiMesh`]
/// so `Surface` respects `ScrollView` / panel clipping without bloating the 240B GPU struct.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct SurfaceDrawEntry {
    pub instance: SurfaceInstance,
    /// Optional logical-pixel clip rectangle `(min_x, min_y, max_x, max_y)`.
    pub clip_rect: Option<[f32; 4]>,
}

/// Sparse Class-C animated border beam GPU instance (`80 bytes`, strictly 16B aligned).
///
/// Kept completely separate from `SurfaceInstanceCompact` so non-beam Surfaces pay zero bytes.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct BorderBeamInstance {
    /// `(cx, cy, half_w, half_h)` in logical pixels.
    pub rect: [f32; 4],
    /// `(tl, tr, br, bl)` corner radii in logical pixels.
    pub radii: [f32; 4],
    /// `(width_px, speed_rps, tail_ratio, phase_offset)`.
    pub params: [f32; 4],
    /// Scissor clip `(min_x, min_y, max_x, max_y)` in logical pixels (`max_x < min_x` = unclipped).
    pub clip_rect: [f32; 4],
    /// `[color_from_rgba8, color_to_rgba8, 0, 0]`.
    pub colors: [u32; 4],
}

impl BorderBeamInstance {
    /// Translates the beam center in logical pixels (used by ScrollView / retained translation).
    pub fn translate(&mut self, delta_x: f32, delta_y: f32) {
        self.rect[0] += delta_x;
        self.rect[1] += delta_y;
    }

    /// Scales and translates the beam geometry in logical pixels.
    pub fn scale_xy_translate(&mut self, delta_x: f32, delta_y: f32, scale_x: f32, scale_y: f32) {
        self.rect[0] = self.rect[0] * scale_x + delta_x;
        self.rect[1] = self.rect[1] * scale_y + delta_y;
        self.rect[2] *= scale_x;
        self.rect[3] *= scale_y;
        let avg_scale = (scale_x + scale_y) * 0.5;
        for r in &mut self.radii {
            *r *= avg_scale;
        }
        self.params[0] *= avg_scale;
    }
}

impl Default for BorderBeamInstance {
    fn default() -> Self {
        Self {
            rect: [0.0; 4],
            radii: [0.0; 4],
            params: [2.0, 0.35, 0.35, 0.0],
            clip_rect: [0.0, 0.0, -1.0, -1.0],
            colors: [0xFFFF_A658, 0xFFFF_8CBC, 0, 0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_gpu_layouts_are_strictly_aligned() {
        assert_eq!(std::mem::size_of::<SurfaceGlobals>(), 32);
        assert_eq!(std::mem::size_of::<SurfaceInstance>(), 240);
        assert_eq!(std::mem::size_of::<SurfaceInstanceCompact>(), 96);
        assert_eq!(std::mem::align_of::<SurfaceInstanceCompact>(), 16);
        assert_eq!(std::mem::size_of::<BorderBeamInstance>(), 80);
        assert_eq!(std::mem::size_of::<BorderBeamInstance>() % 16, 0);
        assert_eq!(std::mem::size_of::<SurfaceGlobals>() % 16, 0);
        assert_eq!(std::mem::size_of::<SurfaceInstance>() % 16, 0);
        assert_eq!(std::mem::align_of::<SurfaceInstance>() % 4, 0);
        assert_eq!(bytemuck::bytes_of(&SurfaceGlobals::zeroed()).len(), 32);
        assert_eq!(bytemuck::bytes_of(&SurfaceInstance::zeroed()).len(), 240);
        assert_eq!(
            bytemuck::bytes_of(&SurfaceInstanceCompact::zeroed()).len(),
            96
        );
    }

    #[test]
    fn f16_pack_unpack_roundtrips_ui_parameter_ranges() {
        let samples = [0.0_f32, -0.0, 0.5, 1.0, -1.0, 12.5, 24.0, 64.0, 245.0, -32.25];
        for &v in &samples {
            let decoded = f16_to_f32(f32_to_f16(v));
            assert!(
                (decoded - v).abs() <= 0.15,
                "f16 roundtrip drift too large for {v}: got {decoded}"
            );
        }
        let packed = pack_f16x2(18.0, 0.45);
        let [a, b] = unpack_f16x2(packed);
        assert!((a - 18.0).abs() < 0.01);
        assert!((b - 0.45).abs() < 0.002);
    }

    #[test]
    fn compact_instance_preserves_rect_clip_and_flags() {
        let mut inst = SurfaceInstance::zeroed();
        inst.rect = [1234.5, 678.25, 320.0, 180.0];
        inst.corner_radii = [16.0, 16.0, 8.0, 8.0];
        inst.shape_cfg = [0.6, 1.5, 2.0, 1.0];
        inst.bg_ambient = [0.2, 0.3, 0.4, 1.0];
        inst.concentric_cfg = [1.0, 12.0, 1.0, 0.85];
        inst.surface_fx = [0.5, 0.4, 0.008, 0.75];
        inst.focus_ring_geom = [4.5, 2.4, 0.65, 0.0];

        let compact = inst.to_compact(42);
        assert_eq!(compact.rect, inst.rect);
        assert_eq!(compact.clip_idx(), 42);
        assert_eq!(compact.flags() & 0x03, 2);
        assert_ne!(compact.flags() & SurfaceInstanceCompact::FLAG_LEGACY_SHADOW, 0);
        assert_ne!(compact.flags() & SurfaceInstanceCompact::FLAG_LIGHT_THEME, 0);
        assert_ne!(compact.flags() & SurfaceInstanceCompact::FLAG_CONCENTRIC, 0);
        let [soft_hi, inset_d] = unpack_f16x2(compact.shadow_glow_packed[3]);
        assert!((soft_hi - 0.75).abs() < 0.01);
        assert!((inset_d - 0.65).abs() < 0.01);
    }

    #[test]
    fn compact_packs_concentric_padding_and_dither_strength_in_96b() {
        let mut inst = SurfaceInstance::default();
        inst.concentric_cfg = [1.0, 22.0, 0.0, 1.0];
        inst.surface_fx[2] = 0.025;
        let compact = SurfaceInstanceCompact::from_instance(&inst, 7);
        assert_eq!(std::mem::size_of_val(&compact), 96);
        assert_eq!(compact.clip_idx(), 7);
        assert_ne!(compact.flags() & SurfaceInstanceCompact::FLAG_CONCENTRIC, 0);
        assert!((compact.concentric_padding_px() - 22.0).abs() < 1e-4);
        assert!((compact.dither_strength() - 0.025).abs() < 0.0015);
    }

    #[test]
    fn outer_corner_mask_packs_into_stroke_align_bits_without_expanding_margin() {
        let inst = SurfaceInstance {
            shape_cfg: [0.0, 4.0, 0.0, 0.0],
            ..SurfaceInstance::default()
        };
        let base_margin = inst.expansion_margin();
        let masked = inst.with_outer_corner_mask([0.12, 0.14, 0.16, 1.0]);
        assert!(masked.is_outer_corner_mask());
        assert_eq!(masked.expansion_margin(), base_margin);
        let compact = masked.to_compact(3);
        assert_eq!(compact.clip_idx(), 3);
        assert_eq!(
            compact.flags() & 0x03,
            SurfaceInstanceCompact::STROKE_ALIGN_INSIDE_OUTER_MASK
        );
    }
}
