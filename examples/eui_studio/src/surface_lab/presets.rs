//! Surface 实验室内置材质预设。

use super::*;

pub(super) fn preset_obsidian_style() -> SurfaceStyle {
    let mut st = SurfaceStyle::default();
    st.radii = SurfaceCornerRadii::all(24.0);
    st.squircle = 0.52;
    st.fill_color = [0.095, 0.118, 0.165, 0.94];
    st.fill_grad_strength = 0.58;
    st.glass_frost = 0.12;
    st.stroke.width = 1.4;
    st.stroke.align = StrokeAlign::Inside;
    st.stroke.color = [0.706, 0.808, 0.945, 0.38];
    st.stroke.gradient_strength = 0.76;
    st.inner_glow.intensity = 0.56;
    st.inner_glow.spread_px = 24.0;
    st.inner_glow.light_angle_deg = 255.0;
    st.inner_glow.warmth = -0.22;
    st.inner_glow.hairline_strength = 0.92;
    st.outer_glow.color = [0.306, 0.553, 1.0];
    st.outer_glow.intensity = 0.22;
    st.outer_glow.radius_px = 28.0;
    st.shadow.offset = [0.0, 18.0];
    st.shadow.blur_radius = 34.0;
    st.shadow.strength = 0.85;
    st.shadow.ambient_tint_mix = 0.68;
    st.shadow.ambient_rgb = [0.05, 0.07, 0.14];
    st.shadow.is_light_theme = false;
    st.shadow.legacy_hard_mode = false;
    st.dither_strength = 0.008;
    st
}

pub(super) fn preset_warm_paper_style() -> SurfaceStyle {
    let mut st = SurfaceStyle::default();
    st.fill_color = [0.988, 0.982, 0.968, 0.97];
    st.fill_grad_strength = 0.22;
    st.radii = SurfaceCornerRadii::all(22.0);
    st.squircle = 0.68;
    st.stroke.color = [0.18, 0.15, 0.12, 0.16];
    st.stroke.width = 1.2;
    st.stroke.align = StrokeAlign::Inside;
    st.stroke.gradient_strength = 0.35;
    st.inner_glow.hairline_strength = 0.55;
    st.inner_glow.intensity = 0.22;
    st.inner_glow.spread_px = 22.0;
    st.inner_glow.warmth = 0.35;
    st.outer_glow.intensity = 0.0;
    st.shadow.offset = [0.0, 14.0];
    st.shadow.legacy_hard_mode = false;
    st.shadow.strength = 0.60;
    st.shadow.blur_radius = 26.0;
    st.shadow.ambient_rgb = [0.24, 0.18, 0.12];
    st.shadow.ambient_tint_mix = 0.64;
    st.shadow.is_light_theme = true;
    st.dither_strength = 0.006;
    st
}

pub(super) fn preset_frosted_glass_style() -> SurfaceStyle {
    let mut st = SurfaceStyle::default();
    st.radii = SurfaceCornerRadii::all(24.0);
    st.squircle = 0.62;
    st.fill_color = [0.12, 0.17, 0.28, 0.34];
    st.fill_grad_strength = 0.42;
    st.glass_frost = 0.35;
    st.stroke.width = 1.3;
    st.stroke.align = StrokeAlign::Inside;
    st.stroke.color = [0.85, 0.93, 1.0, 0.44];
    st.stroke.gradient_strength = 0.82;
    st.inner_glow.intensity = 0.42;
    st.inner_glow.spread_px = 20.0;
    st.inner_glow.warmth = -0.28;
    st.inner_glow.hairline_strength = 1.0;
    st.outer_glow.color = [0.32, 0.72, 1.0];
    st.outer_glow.intensity = 0.18;
    st.outer_glow.radius_px = 24.0;
    st.shadow.offset = [0.0, 16.0];
    st.shadow.blur_radius = 32.0;
    st.shadow.strength = 0.72;
    st.shadow.ambient_tint_mix = 0.72;
    st.shadow.ambient_rgb = [0.06, 0.14, 0.22];
    st.dither_strength = 0.008;
    st
}

pub(super) fn preset_liquid_glass_style() -> SurfaceStyle {
    let mut st = SurfaceStyle::default();
    st.radii = SurfaceCornerRadii::all(28.0);
    st.squircle = 0.78;
    st.fill_color = [0.14, 0.20, 0.34, 0.24];
    st.fill_grad_strength = 0.38;
    st.glass_frost = 0.18;
    st.stroke.width = 1.5;
    st.stroke.align = StrokeAlign::Inside;
    st.stroke.color = [0.90, 0.96, 1.0, 0.56];
    st.stroke.gradient_strength = 0.90;
    st.inner_glow.intensity = 0.52;
    st.inner_glow.spread_px = 24.0;
    st.inner_glow.warmth = -0.18;
    st.inner_glow.hairline_strength = 1.0;
    st.outer_glow.color = [0.42, 0.78, 1.0];
    st.outer_glow.intensity = 0.22;
    st.outer_glow.radius_px = 26.0;
    st.shadow.offset = [0.0, 18.0];
    st.shadow.blur_radius = 34.0;
    st.shadow.strength = 0.68;
    st.shadow.ambient_tint_mix = 0.70;
    st.shadow.ambient_rgb = [0.06, 0.14, 0.22];
    st.dither_strength = 0.008;
    st
}

pub(super) fn preset_soft_ui_style(inset: bool) -> SurfaceStyle {
    let mut st = SurfaceStyle::default();
    st.radii = SurfaceCornerRadii::all(26.0);
    st.squircle = 0.72;
    st.fill_color = if inset {
        [0.915, 0.908, 0.892, 0.98]
    } else {
        [0.945, 0.938, 0.922, 0.98]
    };
    st.fill_grad_strength = 0.18;
    st.stroke.width = 1.0;
    st.stroke.align = StrokeAlign::Inside;
    st.stroke.color = [1.0, 1.0, 1.0, if inset { 0.32 } else { 0.65 }];
    st.stroke.gradient_strength = 0.55;
    st.inner_glow.intensity = if inset { 0.15 } else { 0.28 };
    st.inner_glow.spread_px = 18.0;
    st.inner_glow.warmth = 0.18;
    st.inner_glow.hairline_strength = if inset { 0.15 } else { 0.65 };
    st.outer_glow.intensity = 0.0;
    st.shadow.offset = [0.0, 12.0];
    st.shadow.blur_radius = 24.0;
    st.shadow.strength = if inset { 0.20 } else { 0.52 };
    st.shadow.ambient_rgb = [0.22, 0.19, 0.16];
    st.shadow.ambient_tint_mix = 0.58;
    st.shadow.is_light_theme = true;
    st.dither_strength = 0.006;
    st
}

pub(super) fn preset_border_beam_style() -> SurfaceStyle {
    let mut st = preset_obsidian_style();
    st.radii = SurfaceCornerRadii::all(26.0);
    st.squircle = 0.70;
    st.fill_color = [0.075, 0.092, 0.145, 0.95];
    st.stroke.color = [0.58, 0.72, 1.0, 0.30];
    st.stroke.width = 1.25;
    st.outer_glow.color = [0.46, 0.42, 1.0];
    st.outer_glow.intensity = 0.32;
    st.outer_glow.radius_px = 32.0;
    st
}
