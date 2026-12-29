//! Semantic styling types for the single-pass SDF `Surface` widget.

use cell_graphics::SurfaceInstance;
use math::{Color32, CornerRadii as MathCornerRadii, Rect, Vec2};

use crate::style::Theme;

/// 四角独立圆角（px，顺序与 CSS / EUI 统一：TL, TR, BR, BL）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CornerRadii {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

impl CornerRadii {
    pub const ZERO: Self = Self {
        tl: 0.0,
        tr: 0.0,
        br: 0.0,
        bl: 0.0,
    };

    pub const fn all(r: f32) -> Self {
        Self {
            tl: r,
            tr: r,
            br: r,
            bl: r,
        }
    }

    pub const fn new(tl: f32, tr: f32, br: f32, bl: f32) -> Self {
        Self { tl, tr, br, bl }
    }

    pub const fn to_array(self) -> [f32; 4] {
        [self.tl, self.tr, self.br, self.bl]
    }

    /// 同心圆角公式：`R_inner = max(R_outer - padding, 0)`。
    pub fn concentric_inset(self, padding: f32) -> Self {
        let p = padding.max(0.0);
        Self {
            tl: (self.tl - p).max(0.0),
            tr: (self.tr - p).max(0.0),
            br: (self.br - p).max(0.0),
            bl: (self.bl - p).max(0.0),
        }
    }
}

impl Default for CornerRadii {
    fn default() -> Self {
        Self::all(18.0)
    }
}

impl From<MathCornerRadii> for CornerRadii {
    fn from(r: MathCornerRadii) -> Self {
        Self {
            tl: r.top_left,
            tr: r.top_right,
            br: r.bottom_right,
            bl: r.bottom_left,
        }
    }
}

impl From<CornerRadii> for MathCornerRadii {
    fn from(r: CornerRadii) -> Self {
        MathCornerRadii::new(r.tl, r.tr, r.br, r.bl)
    }
}

/// 描边相对几何轮廓的位置。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum StrokeAlign {
    #[default]
    Inside = 0,
    Center = 1,
    Outside = 2,
}

impl StrokeAlign {
    pub const fn as_f32(self) -> f32 {
        match self {
            Self::Inside => 0.0,
            Self::Center => 1.0,
            Self::Outside => 2.0,
        }
    }

    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::Inside => "内描边",
            Self::Center => "居中",
            Self::Outside => "外描边",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceStroke {
    /// `0.0 – 16.0` px
    pub width: f32,
    pub align: StrokeAlign,
    /// RGBA (`0..=1`, sRGB)
    pub color: [f32; 4],
    /// `0.0 – 1.0` 迎光亮/背光暗渐变强度
    pub gradient_strength: f32,
}

impl Default for SurfaceStroke {
    fn default() -> Self {
        Self {
            width: 1.25,
            align: StrokeAlign::Inside,
            color: [0.85, 0.90, 1.0, 0.28],
            gradient_strength: 0.72,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceInnerGlow {
    /// `0.0 – 1.5`
    pub intensity: f32,
    /// `1.0 – 48.0` px
    pub spread_px: f32,
    /// `0.0 – 360.0` deg
    pub light_angle_deg: f32,
    /// `-1.0` 冷蓝 ~ `0.0` 中性白 ~ `+1.0` 暖琥珀
    pub warmth: f32,
    /// `0.0 – 1.5`（1px 顶部内高光发丝线）
    pub hairline_strength: f32,
}

impl Default for SurfaceInnerGlow {
    fn default() -> Self {
        Self {
            intensity: 0.42,
            spread_px: 18.0,
            light_angle_deg: 245.0,
            warmth: -0.15,
            hairline_strength: 0.85,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceOuterGlow {
    /// RGB (`0..=1`, sRGB)
    pub color: [f32; 3],
    /// `0.0 – 1.5`
    pub intensity: f32,
    /// `2.0 – 80.0` px
    pub radius_px: f32,
}

impl Default for SurfaceOuterGlow {
    fn default() -> Self {
        Self {
            color: [0.36, 0.62, 1.0],
            intensity: 0.22,
            radius_px: 26.0,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceShadow {
    /// `(x, y)` px
    pub offset: [f32; 2],
    /// `2.0 – 72.0` px
    pub blur_radius: f32,
    /// `0.0 – 1.5`
    pub strength: f32,
    /// `0.0 – 1.0` OKLCH 思路环境色混入度
    pub ambient_tint_mix: f32,
    /// 由当前主题提供的环境参考色（零 RT 回读）
    pub ambient_rgb: [f32; 3],
    pub is_light_theme: bool,
    /// 仅用于实验室 A/B 对比（旧版死黑硬影）
    pub legacy_hard_mode: bool,
}

impl Default for SurfaceShadow {
    fn default() -> Self {
        Self {
            offset: [0.0, 14.0],
            blur_radius: 28.0,
            strength: 0.88,
            ambient_tint_mix: 0.48,
            ambient_rgb: [0.10, 0.16, 0.30],
            is_light_theme: false,
            legacy_hard_mode: false,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceFocusRing {
    pub color: [f32; 3],
    /// 默认 `4.5` px
    pub gap_px: f32,
    /// 默认 `2.4` px
    pub width_px: f32,
}

impl Default for SurfaceFocusRing {
    fn default() -> Self {
        Self {
            color: [0.38, 0.68, 1.0],
            gap_px: 4.5,
            width_px: 2.4,
        }
    }
}

/// 挂接在 `Surface` 上的轻量稀疏修饰器（不膨胀静态 240B `SurfaceInstance`）。
///
/// 遵循架构纪律：`BorderBeam` 等动态边框光效不再作为独立容器控件，而是作为可选 Effect 叠加。
#[derive(Clone, Debug, PartialEq)]
pub enum SurfaceEffect {
    /// 稀疏动态流光边框修饰参数。
    BorderBeam {
        color_from: Color32,
        color_to: Color32,
        width_px: f32,
        speed_rps: f32,
        hover_only: bool,
    },
}

/// 完整 `Surface` 视觉样式定义。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceStyle {
    pub radii: CornerRadii,
    /// `0.0`（圆弧）– `1.0`（连续超椭圆）
    pub squircle: f32,
    pub fill_color: [f32; 4],
    /// `0.0 – 1.0`
    pub fill_grad_strength: f32,
    /// `0.0 – 1.0`（零 RT 解析高光通透）
    pub glass_frost: f32,
    pub stroke: SurfaceStroke,
    pub inner_glow: SurfaceInnerGlow,
    pub outer_glow: SurfaceOuterGlow,
    pub shadow: SurfaceShadow,
    pub focus_ring: SurfaceFocusRing,
    /// `0.0 – 0.04`（默认 `0.008`）
    pub dither_strength: f32,
}

impl Default for SurfaceStyle {
    fn default() -> Self {
        Self {
            radii: CornerRadii::all(22.0),
            squircle: 0.45,
            fill_color: [0.11, 0.135, 0.19, 0.90],
            fill_grad_strength: 0.55,
            glass_frost: 0.35,
            stroke: SurfaceStroke::default(),
            inner_glow: SurfaceInnerGlow::default(),
            outer_glow: SurfaceOuterGlow::default(),
            shadow: SurfaceShadow::default(),
            focus_ring: SurfaceFocusRing::default(),
            dither_strength: 0.008,
        }
    }
}

impl SurfaceStyle {
    /// 按当前 EUI `Theme` 适配亮/暗色调与焦点色。
    pub fn from_theme(theme: &Theme) -> Self {
        let c = |col: Color32| -> [f32; 4] {
            [
                col.r() as f32 / 255.0,
                col.g() as f32 / 255.0,
                col.b() as f32 / 255.0,
                col.a() as f32 / 255.0,
            ]
        };
        let accent = c(theme.palette.accent);
        let bg = c(theme.palette.surface);
        let border = c(theme.palette.border);
        let is_light = (bg[0] * 0.299 + bg[1] * 0.587 + bg[2] * 0.114) > 0.55;
        let mut style = Self::default();
        style.fill_color = [bg[0], bg[1], bg[2], if is_light { 0.94 } else { 0.90 }];
        style.stroke.color = [
            border[0],
            border[1],
            border[2],
            if is_light { 0.55 } else { 0.34 },
        ];
        style.outer_glow.color = [accent[0], accent[1], accent[2]];
        style.focus_ring.color = [accent[0], accent[1], accent[2]];
        style.shadow.is_light_theme = is_light;
        style.shadow.ambient_rgb = if is_light {
            [0.24, 0.30, 0.44]
        } else {
            [accent[0] * 0.35, accent[1] * 0.38, accent[2] * 0.55]
        };
        style
    }

    /// 为浮动工具窗口（`Window`）定制的高质感单 Pass SDF 材质预设（自动区分明暗主题）。
    pub fn floating_window(theme: &Theme) -> Self {
        let c = |col: Color32| -> [f32; 4] {
            [
                col.r() as f32 / 255.0,
                col.g() as f32 / 255.0,
                col.b() as f32 / 255.0,
                col.a() as f32 / 255.0,
            ]
        };
        let accent = c(theme.palette.accent);
        let bg = c(theme.palette.surface);
        let border = c(theme.palette.border);
        let is_light = (bg[0] * 0.299 + bg[1] * 0.587 + bg[2] * 0.114) > 0.55;

        if is_light {
            Self {
                radii: CornerRadii::all(12.0),
                squircle: 0.45,
                fill_color: [bg[0], bg[1], bg[2], 0.96],
                fill_grad_strength: 0.22,
                glass_frost: 0.08,
                stroke: SurfaceStroke {
                    width: 1.0,
                    align: StrokeAlign::Inside,
                    color: [border[0], border[1], border[2], 0.48],
                    gradient_strength: 0.55,
                },
                inner_glow: SurfaceInnerGlow {
                    intensity: 0.26,
                    spread_px: 18.0,
                    light_angle_deg: 252.0,
                    warmth: 0.12,
                    hairline_strength: 0.88,
                },
                outer_glow: SurfaceOuterGlow {
                    color: [accent[0], accent[1], accent[2]],
                    intensity: 0.0,
                    radius_px: 22.0,
                },
                shadow: SurfaceShadow {
                    offset: [0.0, 14.0],
                    blur_radius: 30.0,
                    strength: 0.72,
                    ambient_tint_mix: 0.46,
                    ambient_rgb: [0.22, 0.25, 0.36],
                    is_light_theme: true,
                    legacy_hard_mode: false,
                },
                focus_ring: SurfaceFocusRing {
                    color: [accent[0], accent[1], accent[2]],
                    gap_px: 3.5,
                    width_px: 2.0,
                },
                dither_strength: 0.008,
            }
        } else {
            Self {
                radii: CornerRadii::all(12.0),
                squircle: 0.45,
                fill_color: [bg[0], bg[1], bg[2], 0.94],
                fill_grad_strength: 0.46,
                glass_frost: 0.14,
                stroke: SurfaceStroke {
                    width: 1.1,
                    align: StrokeAlign::Inside,
                    color: [
                        (border[0] * 0.55 + 0.45).min(1.0),
                        (border[1] * 0.55 + 0.48).min(1.0),
                        (border[2] * 0.50 + 0.55).min(1.0),
                        0.28,
                    ],
                    gradient_strength: 0.72,
                },
                inner_glow: SurfaceInnerGlow {
                    intensity: 0.44,
                    spread_px: 20.0,
                    light_angle_deg: 252.0,
                    warmth: -0.14,
                    hairline_strength: 0.92,
                },
                outer_glow: SurfaceOuterGlow {
                    color: [accent[0], accent[1], accent[2]],
                    intensity: 0.10,
                    radius_px: 26.0,
                },
                shadow: SurfaceShadow {
                    offset: [0.0, 16.0],
                    blur_radius: 34.0,
                    strength: 0.92,
                    ambient_tint_mix: 0.56,
                    ambient_rgb: [0.04, 0.07, 0.15],
                    is_light_theme: false,
                    legacy_hard_mode: false,
                },
                focus_ring: SurfaceFocusRing {
                    color: [accent[0], accent[1], accent[2]],
                    gap_px: 3.5,
                    width_px: 2.0,
                },
                dither_strength: 0.008,
            }
        }
    }

    /// 按给定几何与交互态打包 240B `SurfaceInstance`，供 `Surface`、`Window` 等控件复用。
    #[allow(clippy::too_many_arguments)]
    pub fn build_instance(
        &self,
        bounds: Rect,
        scale: f32,
        lift_px: f32,
        pointer_local: Vec2,
        pointer_mix: f32,
        hover_boost: f32,
        focus_alpha: f32,
        opacity_mul: f32,
        concentric_preview: bool,
        padding: f32,
    ) -> SurfaceInstance {
        let size = bounds.size();
        let center = (bounds.min + bounds.max) * 0.5;
        let scale = scale.max(0.1);
        let half_w = (size.x * 0.5 * scale).max(1.0);
        let half_h = (size.y * 0.5 * scale).max(1.0);
        let sh_y = self.shadow.offset[1] + lift_px;
        let sh_blur = (self.shadow.blur_radius + lift_px * 1.15).max(1.0);
        let angle_rad = self.inner_glow.light_angle_deg.to_radians();

        SurfaceInstance {
            rect: [center.x, center.y, half_w, half_h],
            corner_radii: self.radii.to_array(),
            shape_cfg: [
                self.squircle.clamp(0.0, 1.0),
                self.stroke.width.max(0.0),
                self.stroke.align.as_f32(),
                if self.shadow.legacy_hard_mode { 1.0 } else { 0.0 },
            ],
            fill_color: self.fill_color,
            stroke_color: self.stroke.color,
            inner_spec: [
                self.inner_glow.intensity.max(0.0),
                self.inner_glow.spread_px.max(1.0),
                angle_rad,
                self.inner_glow.warmth.clamp(-1.0, 1.0),
            ],
            outer_glow: [
                self.outer_glow.color[0],
                self.outer_glow.color[1],
                self.outer_glow.color[2],
                self.outer_glow.intensity.max(0.0),
            ],
            edge_cfg: [
                self.outer_glow.radius_px.max(1.0),
                self.inner_glow.hairline_strength.max(0.0),
                self.stroke.gradient_strength.clamp(0.0, 1.0),
                self.glass_frost.clamp(0.0, 1.0),
            ],
            shadow_offset: [
                self.shadow.offset[0],
                sh_y,
                sh_blur,
                self.shadow.strength.max(0.0),
            ],
            surface_fx: [
                self.shadow.ambient_tint_mix.clamp(0.0, 1.0),
                self.fill_grad_strength.clamp(0.0, 1.0),
                self.dither_strength.clamp(0.0, 0.04),
                0.0,
            ],
            bg_ambient: [
                self.shadow.ambient_rgb[0],
                self.shadow.ambient_rgb[1],
                self.shadow.ambient_rgb[2],
                if self.shadow.is_light_theme { 1.0 } else { 0.0 },
            ],
            concentric_cfg: [
                if concentric_preview { 1.0 } else { 0.0 },
                padding.max(0.0),
                1.0,
                opacity_mul.clamp(0.0, 1.0),
            ],
            pointer_cfg: [
                pointer_local.x,
                pointer_local.y,
                pointer_mix.clamp(0.0, 1.0),
                hover_boost.max(0.0),
            ],
            focus_ring_cfg: [
                self.focus_ring.color[0],
                self.focus_ring.color[1],
                self.focus_ring.color[2],
                focus_alpha.clamp(0.0, 1.0),
            ],
            focus_ring_geom: [
                self.focus_ring.gap_px.max(0.0),
                self.focus_ring.width_px.max(0.0),
                0.0,
                0.0,
            ],
        }
    }

    /// 导出可读的 Rust 初始化代码（供 EUI Studio 一键复制）。
    pub fn to_rust_snippet(&self) -> String {
        format!(
            "SurfaceStyle {{\n    radii: CornerRadii::new({:.1}, {:.1}, {:.1}, {:.1}),\n    squircle: {:.2},\n    fill_color: [{:.3}, {:.3}, {:.3}, {:.3}],\n    fill_grad_strength: {:.2},\n    glass_frost: {:.2},\n    stroke: SurfaceStroke {{ width: {:.2}, align: StrokeAlign::{:?}, color: [{:.3}, {:.3}, {:.3}, {:.3}], gradient_strength: {:.2} }},\n    inner_glow: SurfaceInnerGlow {{ intensity: {:.2}, spread_px: {:.1}, light_angle_deg: {:.1}, warmth: {:.2}, hairline_strength: {:.2} }},\n    outer_glow: SurfaceOuterGlow {{ color: [{:.3}, {:.3}, {:.3}], intensity: {:.2}, radius_px: {:.1} }},\n    shadow: SurfaceShadow {{ offset: [{:.1}, {:.1}], blur_radius: {:.1}, strength: {:.2}, ambient_tint_mix: {:.2}, ambient_rgb: [{:.3}, {:.3}, {:.3}], is_light_theme: {}, legacy_hard_mode: {} }},\n    focus_ring: SurfaceFocusRing {{ color: [{:.3}, {:.3}, {:.3}], gap_px: {:.1}, width_px: {:.1} }},\n    dither_strength: {:.4},\n}}",
            self.radii.tl,
            self.radii.tr,
            self.radii.br,
            self.radii.bl,
            self.squircle,
            self.fill_color[0],
            self.fill_color[1],
            self.fill_color[2],
            self.fill_color[3],
            self.fill_grad_strength,
            self.glass_frost,
            self.stroke.width,
            self.stroke.align,
            self.stroke.color[0],
            self.stroke.color[1],
            self.stroke.color[2],
            self.stroke.color[3],
            self.stroke.gradient_strength,
            self.inner_glow.intensity,
            self.inner_glow.spread_px,
            self.inner_glow.light_angle_deg,
            self.inner_glow.warmth,
            self.inner_glow.hairline_strength,
            self.outer_glow.color[0],
            self.outer_glow.color[1],
            self.outer_glow.color[2],
            self.outer_glow.intensity,
            self.outer_glow.radius_px,
            self.shadow.offset[0],
            self.shadow.offset[1],
            self.shadow.blur_radius,
            self.shadow.strength,
            self.shadow.ambient_tint_mix,
            self.shadow.ambient_rgb[0],
            self.shadow.ambient_rgb[1],
            self.shadow.ambient_rgb[2],
            self.shadow.is_light_theme,
            self.shadow.legacy_hard_mode,
            self.focus_ring.color[0],
            self.focus_ring.color[1],
            self.focus_ring.color[2],
            self.focus_ring.gap_px,
            self.focus_ring.width_px,
            self.dither_strength,
        )
    }

    /// 导出结构化 JSON 文本（供 EUI Studio 一键复制）。
    pub fn to_json_string(&self) -> String {
        #[derive(Clone, Copy)]
        struct JsonF32(f32);
        impl std::fmt::Display for JsonF32 {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                if self.0.is_finite() {
                    write!(f, "{}", self.0)
                } else {
                    f.write_str("null")
                }
            }
        }
        let n = JsonF32;
        let f = &self.fill_color;
        let sc = &self.stroke.color;
        let og = &self.outer_glow.color;
        let sa = &self.shadow.ambient_rgb;
        let fr = &self.focus_ring.color;
        format!(
            concat!(
                r#"{{"radii":{{"tl":{},"tr":{},"br":{},"bl":{}}},"#,
                r#""squircle":{},"fill_color":[{},{},{},{}],"fill_grad_strength":{},"glass_frost":{},"#,
                r#""stroke":{{"width":{},"align":"{:?}","color":[{},{},{},{}],"gradient_strength":{}}},"#,
                r#""inner_glow":{{"intensity":{},"spread_px":{},"light_angle_deg":{},"warmth":{},"hairline_strength":{}}},"#,
                r#""outer_glow":{{"color":[{},{},{}],"intensity":{},"radius_px":{}}},"#,
                r#""shadow":{{"offset":[{},{}],"blur_radius":{},"strength":{},"ambient_tint_mix":{},"ambient_rgb":[{},{},{}],"is_light_theme":{},"legacy_hard_mode":{}}},"#,
                r#""focus_ring":{{"color":[{},{},{}],"gap_px":{},"width_px":{}}},"#,
                r#""dither_strength":{}}}"#
            ),
            n(self.radii.tl), n(self.radii.tr), n(self.radii.br), n(self.radii.bl),
            n(self.squircle), n(f[0]), n(f[1]), n(f[2]), n(f[3]), n(self.fill_grad_strength), n(self.glass_frost),
            n(self.stroke.width), self.stroke.align, n(sc[0]), n(sc[1]), n(sc[2]), n(sc[3]), n(self.stroke.gradient_strength),
            n(self.inner_glow.intensity), n(self.inner_glow.spread_px), n(self.inner_glow.light_angle_deg), n(self.inner_glow.warmth), n(self.inner_glow.hairline_strength),
            n(og[0]), n(og[1]), n(og[2]), n(self.outer_glow.intensity), n(self.outer_glow.radius_px),
            n(self.shadow.offset[0]), n(self.shadow.offset[1]), n(self.shadow.blur_radius), n(self.shadow.strength), n(self.shadow.ambient_tint_mix), n(sa[0]), n(sa[1]), n(sa[2]), self.shadow.is_light_theme, self.shadow.legacy_hard_mode,
            n(fr[0]), n(fr[1]), n(fr[2]), n(self.focus_ring.gap_px), n(self.focus_ring.width_px),
            n(self.dither_strength),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concentric_inset_clamps_to_zero_without_negatives() {
        let outer = CornerRadii::new(24.0, 12.0, 6.0, 0.0);
        let inner = outer.concentric_inset(10.0);
        assert_eq!(inner, CornerRadii::new(14.0, 2.0, 0.0, 0.0));
        // Negative padding is clamped to 0 (no outward blow-up).
        assert_eq!(outer.concentric_inset(-5.0), outer);
    }

    #[test]
    fn to_json_string_sanitizes_non_finite_floats_to_null() {
        let mut style = SurfaceStyle::default();
        style.squircle = f32::NAN;
        style.radii.tl = f32::INFINITY;
        style.inner_glow.warmth = f32::NEG_INFINITY;

        let json = style.to_json_string();
        let parsed: serde_json::Value =
            serde_json::from_str(&json).expect("to_json_string must always produce valid JSON");
        assert!(parsed["squircle"].is_null());
        assert!(parsed["radii"]["tl"].is_null());
        assert!(parsed["inner_glow"]["warmth"].is_null());
        assert!(parsed["radii"]["tr"].is_number());
    }
}
