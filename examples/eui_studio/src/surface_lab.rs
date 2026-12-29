//! EUI Studio「实验室 → Surface」实时实验室。
//!
//! 全面展示 Cell 新一代 Surface × 三层视觉特效（Class A / B / C）× Early-Z 深度管线：
//! - 双舞台模式：`Hero 精调舞台`（单卡深度调参 + 同心圆角微仪表盘）与 `三层矩阵 Gallery`（2×3 材质展墙，O(1) 共享 BackdropGroup）；
//! - 5 种科学测试背景（深空曜石 / 温润浅纸 / 渐变网格舞台 / 柔和极光底色 / 透明棋盘格）；
//! - Class A（0 RT 单 Pass 解析 SDF：`SoftUiDualShadow` 凸起/凹槽、方向性渐变描边、1px 发丝线、内外发光、第 3 代 erf() 环境影）；
//! - Class B（共享 Dual Kawase 金字塔：`BackdropBlur` 霜雾毛玻璃、`GlassRefraction` 液态折射色散）；
//! - Class C（稀疏 80B `BorderBeam` 流光叠加 Batch、`GroupOpacity`、`LayerBlur`）；
//! - 实时 `EarlyZStats` 管线遥测 HUD（Pass 1 Opaque / Pass 2 Transparent / Clipped / Surfaces / Beams）与 XML/JSON/Rust 导出。

use std::{any::Any, collections::BTreeMap, sync::Arc};

use eui::{
    EffectTier, EventContext, HitTestBehavior, LayoutConstraints, MotionPreset, MotionTheme,
    NodeDecorations, PointerButton, PointerEvent, PointerEventKind, Renderer, StrokeAlign,
    StrokeStyle, Surface, SurfaceCornerRadii, SurfaceInteractionState, SurfaceStyle, Theme,
    UiEffect, UiEvent, UiEventKind, UiValue, Widget, WidgetId, WidgetInvalidation, WidgetPolicy,
    WidgetSurface,
    coalesce_backdrop_groups, render_decorated_node, render_decorated_surface,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

/// 舞台视图模式：Hero 精调单卡 vs 2×3 三层材质矩阵展墙。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SurfaceStageMode {
    #[default]
    Hero,
    Gallery,
}

impl SurfaceStageMode {
    pub fn index(self) -> usize {
        match self {
            Self::Hero => 0,
            Self::Gallery => 1,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        match idx {
            1 => Self::Gallery,
            _ => Self::Hero,
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "hero" => Some(Self::Hero),
            "gallery" | "matrix" => Some(Self::Gallery),
            _ => None,
        }
    }
}

/// Class B 背景材质模式（共享 Dual Kawase 金字塔）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SurfaceBackdropMode {
    #[default]
    None,
    BackdropBlur,
    GlassRefraction,
}

impl SurfaceBackdropMode {
    pub fn index(self) -> usize {
        match self {
            Self::None => 0,
            Self::BackdropBlur => 1,
            Self::GlassRefraction => 2,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        match idx {
            1 => Self::BackdropBlur,
            2 => Self::GlassRefraction,
            _ => Self::None,
        }
    }
}

/// 实时 Early-Z 与三层管线遥测快照（由 `EuiStudio::observe_host_frame` 每帧喂入）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SurfaceTelemetrySnapshot {
    pub total_orders: u32,
    pub opaque_quad_count: u32,
    pub transparent_tris: u32,
    pub surface_count: u32,
    pub border_beam_count: u32,
    pub fully_clipped_opaque_quads: u32,
    pub gpu_early_z_active: bool,
    pub frame_ms: f32,
}

impl SurfaceTelemetrySnapshot {
    /// Compares structural pipeline metrics while ignoring per-frame `frame_ms` jitter
    /// so observing a presented frame never triggers a self-sustaining redraw loop.
    pub fn structural_eq(&self, other: &Self) -> bool {
        self.total_orders == other.total_orders
            && self.opaque_quad_count == other.opaque_quad_count
            && self.transparent_tris == other.transparent_tris
            && self.surface_count == other.surface_count
            && self.border_beam_count == other.border_beam_count
            && self.fully_clipped_opaque_quads == other.fully_clipped_opaque_quads
            && self.gpu_early_z_active == other.gpu_early_z_active
    }
}

/// 5 种科学测试背景（覆盖暗色、浅色、网格、极光、Premultiplied Alpha 棋盘格）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SurfaceLabBackground {
    #[default]
    Obsidian,
    WarmPaper,
    GridStage,
    SoftAurora,
    TransparentCheckerboard,
}

impl SurfaceLabBackground {
    pub const ALL: [Self; 5] = [
        Self::Obsidian,
        Self::WarmPaper,
        Self::GridStage,
        Self::SoftAurora,
        Self::TransparentCheckerboard,
    ];

    pub fn from_index(idx: usize) -> Self {
        match idx {
            1 => Self::WarmPaper,
            2 => Self::GridStage,
            3 => Self::SoftAurora,
            4 => Self::TransparentCheckerboard,
            _ => Self::Obsidian,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Obsidian => 0,
            Self::WarmPaper => 1,
            Self::GridStage => 2,
            Self::SoftAurora => 3,
            Self::TransparentCheckerboard => 4,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Obsidian => "obsidian",
            Self::WarmPaper => "warm_paper",
            Self::GridStage => "grid_stage",
            Self::SoftAurora => "soft_aurora",
            Self::TransparentCheckerboard => "checkerboard",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "obsidian" => Some(Self::Obsidian),
            "warm_paper" | "paper" => Some(Self::WarmPaper),
            "grid_stage" | "grid" => Some(Self::GridStage),
            "soft_aurora" | "aurora" => Some(Self::SoftAurora),
            "checkerboard" | "transparent" => Some(Self::TransparentCheckerboard),
            _ => None,
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Obsidian => "深空曜石",
            Self::WarmPaper => "温润浅纸",
            Self::GridStage => "渐变网格舞台",
            Self::SoftAurora => "柔和极光底色",
            Self::TransparentCheckerboard => "透明棋盘格",
        }
    }

    /// 推荐的环境阴影底色（用于第 3 代 `erf()` 环境色阴影联动）。
    pub fn ambient_shadow_rgb(self) -> [f32; 3] {
        match self {
            Self::Obsidian => [0.05, 0.07, 0.14],
            Self::WarmPaper => [0.22, 0.18, 0.15],
            Self::GridStage => [0.07, 0.11, 0.22],
            Self::SoftAurora => [0.06, 0.14, 0.20],
            Self::TransparentCheckerboard => [0.08, 0.12, 0.20],
        }
    }

    pub fn is_light(self) -> bool {
        matches!(self, Self::WarmPaper | Self::TransparentCheckerboard)
    }
}

/// Surface 实验室完整调参状态。
#[derive(Clone, Debug)]
pub struct SurfaceLabState {
    pub stage_mode: SurfaceStageMode,
    pub active_preset_key: String,
    pub active_preset_title: String,
    pub background: SurfaceLabBackground,
    pub style: SurfaceStyle,
    pub lock_radii: bool,
    pub padding: f32,
    pub concentric_preview: bool,
    pub forced_state: Option<SurfaceInteractionState>,
    pub shadow_enabled: bool,
    pub saved_shadow_strength: f32,
    pub ambient_tint_enabled: bool,
    // Class A: Soft UI Dual Shadow
    pub soft_ui_enabled: bool,
    pub soft_ui_inset: bool,
    pub soft_ui_highlight: f32,
    pub soft_ui_depth: f32,
    // Class B: BackdropBlur / GlassRefraction
    pub backdrop_mode: SurfaceBackdropMode,
    pub backdrop_blur_radius: f32,
    pub backdrop_saturation: f32,
    pub glass_refraction: f32,
    pub glass_dispersion: f32,
    // Class C: Sparse BorderBeam & GroupOpacity
    pub border_beam_enabled: bool,
    pub border_beam_speed: f32,
    pub border_beam_width: f32,
    pub border_beam_tail: f32,
    pub group_opacity: f32,
    // Live Early-Z telemetry
    pub telemetry: SurfaceTelemetrySnapshot,
}

fn preset_obsidian_style() -> SurfaceStyle {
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

fn preset_warm_paper_style() -> SurfaceStyle {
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

fn preset_frosted_glass_style() -> SurfaceStyle {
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

fn preset_liquid_glass_style() -> SurfaceStyle {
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

fn preset_soft_ui_style(inset: bool) -> SurfaceStyle {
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

fn preset_border_beam_style() -> SurfaceStyle {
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

impl Default for SurfaceLabState {
    fn default() -> Self {
        let style = preset_obsidian_style();
        let mut s = Self {
            stage_mode: SurfaceStageMode::Hero,
            active_preset_key: "eui_dark".to_owned(),
            active_preset_title: "曜石精密 · Obsidian Precision".to_owned(),
            background: SurfaceLabBackground::Obsidian,
            saved_shadow_strength: style.shadow.strength,
            style,
            lock_radii: true,
            padding: 16.0,
            concentric_preview: true,
            forced_state: None,
            shadow_enabled: true,
            ambient_tint_enabled: true,
            soft_ui_enabled: false,
            soft_ui_inset: false,
            soft_ui_highlight: 0.82,
            soft_ui_depth: 0.78,
            backdrop_mode: SurfaceBackdropMode::None,
            backdrop_blur_radius: 20.0,
            backdrop_saturation: 1.32,
            glass_refraction: 0.62,
            glass_dispersion: 0.45,
            border_beam_enabled: false,
            border_beam_speed: 0.36,
            border_beam_width: 2.2,
            border_beam_tail: 0.32,
            group_opacity: 1.0,
            telemetry: SurfaceTelemetrySnapshot::default(),
        };
        s.sync_ambient_color();
        s
    }
}

impl SurfaceLabState {
    pub fn sync_ambient_color(&mut self) {
        self.style.shadow.is_light_theme = self.background.is_light();
        if self.ambient_tint_enabled {
            self.style.shadow.ambient_rgb = self.background.ambient_shadow_rgb();
            if self.style.shadow.ambient_tint_mix < 0.05 {
                self.style.shadow.ambient_tint_mix = 0.48;
            }
        } else {
            self.style.shadow.ambient_rgb = [0.0, 0.0, 0.0];
            self.style.shadow.ambient_tint_mix = 0.0;
        }
    }

    /// 构建当前 Hero 卡片的三层 `NodeDecorations` 描述（Class A + B + C）。
    pub fn build_decorations(&self) -> NodeDecorations {
        let mut dec = NodeDecorations::empty()
            .with_surface(self.style)
            .with_concentric_padding(self.padding);

        if self.soft_ui_enabled {
            dec.push_effect(UiEffect::SoftUiDualShadow {
                highlight_strength: self.soft_ui_highlight,
                inset_mode: self.soft_ui_inset,
                depth: self.soft_ui_depth,
            });
        }

        match self.backdrop_mode {
            SurfaceBackdropMode::None => {}
            SurfaceBackdropMode::BackdropBlur => {
                dec.push_effect(UiEffect::BackdropBlur {
                    radius: self.backdrop_blur_radius,
                    saturation: self.backdrop_saturation,
                    tint: None,
                });
            }
            SurfaceBackdropMode::GlassRefraction => {
                dec.push_effect(UiEffect::GlassRefraction {
                    blur_radius: self.backdrop_blur_radius.min(18.0),
                    refract_strength: self.glass_refraction,
                    edge_thickness: 20.0,
                    dispersion: self.glass_dispersion,
                    specular_intensity: 0.85,
                });
            }
        }

        if self.border_beam_enabled {
            dec.push_effect(UiEffect::BorderBeam {
                color_from: Color32::from_rgb(56, 189, 248), // #38bdf8
                color_to: Color32::from_rgb(168, 85, 247),   // #a855f7
                speed_rps: self.border_beam_speed,
                width_px: self.border_beam_width,
                tail_ratio: self.border_beam_tail,
            });
        }

        if self.group_opacity < 0.995 {
            dec.push_effect(UiEffect::GroupOpacity(self.group_opacity));
        }

        dec
    }

    pub fn active_tier_badge(&self) -> &'static str {
        let dec = self.build_decorations();
        let cls = dec.classify_for_leaf(true);
        if cls.border_beam.is_some() {
            "Class C · 80B 流光"
        } else if cls.needs_filter_layer {
            "Class C · 离屏滤波"
        } else if cls.needs_backdrop_pass {
            match self.backdrop_mode {
                SurfaceBackdropMode::GlassRefraction => "Class B · 液态折射",
                _ => "Class B · 共享 Kawase",
            }
        } else if self.soft_ui_enabled {
            "Class A · Soft UI"
        } else {
            "Class A · 0 RT SDF"
        }
    }

    pub fn active_pipeline_summary(&self) -> &'static str {
        let dec = self.build_decorations();
        let cls = dec.classify_for_leaf(true);
        match cls.highest_tier {
            Some(EffectTier::ClassC) if cls.border_beam.is_some() => "96B IR + 80B BEAM",
            Some(EffectTier::ClassC) => "FILTER LAYER RT",
            Some(EffectTier::ClassB) => "O(1) KAWASE + 96B",
            _ => "96B IR · 0 RT",
        }
    }

    pub fn apply_preset(&mut self, preset: &str) -> bool {
        let mode_keep = self.stage_mode;
        let telemetry_keep = self.telemetry;
        let ok = match preset {
            "eui_dark" | "obsidian" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                true
            }
            "warm_paper" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "warm_paper".to_owned();
                self.active_preset_title = "温润浅纸 · Warm Paper".to_owned();
                self.background = SurfaceLabBackground::WarmPaper;
                self.style = preset_warm_paper_style();
                self.saved_shadow_strength = self.style.shadow.strength;
                self.shadow_enabled = true;
                self.ambient_tint_enabled = true;
                true
            }
            "frosted_glass" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "frosted_glass".to_owned();
                self.active_preset_title = "霜雾毛玻璃 · Frosted Kawase".to_owned();
                self.background = SurfaceLabBackground::SoftAurora;
                self.style = preset_frosted_glass_style();
                self.saved_shadow_strength = self.style.shadow.strength;
                self.backdrop_mode = SurfaceBackdropMode::BackdropBlur;
                self.backdrop_blur_radius = 22.0;
                self.backdrop_saturation = 1.38;
                self.sync_ambient_color();
                true
            }
            "liquid_glass" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "liquid_glass".to_owned();
                self.active_preset_title = "液态折射 · Liquid Glass".to_owned();
                self.background = SurfaceLabBackground::SoftAurora;
                self.style = preset_liquid_glass_style();
                self.saved_shadow_strength = self.style.shadow.strength;
                self.backdrop_mode = SurfaceBackdropMode::GlassRefraction;
                self.backdrop_blur_radius = 12.0;
                self.glass_refraction = 0.65;
                self.glass_dispersion = 0.48;
                self.sync_ambient_color();
                true
            }
            "soft_convex" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "soft_convex".to_owned();
                self.active_preset_title = "新拟态凸起 · Soft UI Convex".to_owned();
                self.background = SurfaceLabBackground::WarmPaper;
                self.style = preset_soft_ui_style(false);
                self.saved_shadow_strength = self.style.shadow.strength;
                self.soft_ui_enabled = true;
                self.soft_ui_inset = false;
                self.soft_ui_highlight = 0.90;
                self.soft_ui_depth = 0.85;
                self.sync_ambient_color();
                true
            }
            "soft_inset" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "soft_inset".to_owned();
                self.active_preset_title = "新拟态凹槽 · Soft UI Inset".to_owned();
                self.background = SurfaceLabBackground::WarmPaper;
                self.style = preset_soft_ui_style(true);
                self.saved_shadow_strength = self.style.shadow.strength;
                self.soft_ui_enabled = true;
                self.soft_ui_inset = true;
                self.soft_ui_highlight = 0.84;
                self.soft_ui_depth = 0.82;
                self.sync_ambient_color();
                true
            }
            "border_beam" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "border_beam".to_owned();
                self.active_preset_title = "流光聚焦 · Sparse BorderBeam".to_owned();
                self.background = SurfaceLabBackground::Obsidian;
                self.style = preset_border_beam_style();
                self.saved_shadow_strength = self.style.shadow.strength;
                self.border_beam_enabled = true;
                self.border_beam_speed = 0.38;
                self.border_beam_width = 2.2;
                self.border_beam_tail = 0.34;
                self.sync_ambient_color();
                true
            }
            "node_selected" | "neon_focus" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "node_selected".to_owned();
                self.active_preset_title = "高亮聚焦 · Neon Focus".to_owned();
                self.background = SurfaceLabBackground::SoftAurora;
                let mut st = preset_border_beam_style();
                st.focus_ring.color = [0.38, 0.74, 1.0];
                st.focus_ring.width_px = 2.5;
                st.focus_ring.gap_px = 4.0;
                self.saved_shadow_strength = st.shadow.strength;
                self.style = st;
                self.forced_state = Some(SurfaceInteractionState::Focus);
                self.sync_ambient_color();
                true
            }
            "asym_badge" | "asymmetric" => {
                *self = Self::default();
                self.stage_mode = mode_keep;
                self.telemetry = telemetry_keep;
                self.active_preset_key = "asym_badge".to_owned();
                self.active_preset_title = "不对称斜角 · Asymmetric".to_owned();
                self.background = SurfaceLabBackground::GridStage;
                let mut st = preset_obsidian_style();
                st.radii = SurfaceCornerRadii::new(40.0, 12.0, 40.0, 12.0);
                st.squircle = 0.75;
                st.stroke.width = 2.0;
                st.stroke.align = StrokeAlign::Center;
                self.saved_shadow_strength = st.shadow.strength;
                self.style = st;
                self.lock_radii = false;
                self.padding = 14.0;
                self.sync_ambient_color();
                true
            }
            "reset" => {
                *self = Self::default();
                self.telemetry = telemetry_keep;
                true
            }
            _ => false,
        };
        ok
    }

    pub fn forced_state_index(&self) -> usize {
        match self.forced_state {
            None => 0,
            Some(SurfaceInteractionState::Rest) => 1,
            Some(SurfaceInteractionState::Hover) => 2,
            Some(SurfaceInteractionState::Active) => 3,
            Some(SurfaceInteractionState::Focus) => 4,
            Some(SurfaceInteractionState::Disabled) => 5,
        }
    }

    pub fn set_forced_state_index(&mut self, idx: usize) {
        self.forced_state = match idx {
            1 => Some(SurfaceInteractionState::Rest),
            2 => Some(SurfaceInteractionState::Hover),
            3 => Some(SurfaceInteractionState::Active),
            4 => Some(SurfaceInteractionState::Focus),
            5 => Some(SurfaceInteractionState::Disabled),
            _ => None,
        };
    }

    pub fn stroke_align_index(&self) -> usize {
        match self.style.stroke.align {
            StrokeAlign::Inside => 0,
            StrokeAlign::Center => 1,
            StrokeAlign::Outside => 2,
        }
    }

    pub fn set_stroke_align_index(&mut self, idx: usize) {
        self.style.stroke.align = match idx {
            1 => StrokeAlign::Center,
            2 => StrokeAlign::Outside,
            _ => StrokeAlign::Inside,
        };
    }

    pub fn to_rust_snippet(&self) -> String {
        let mut out = self.style.to_rust_snippet();
        if self.soft_ui_enabled || self.backdrop_mode != SurfaceBackdropMode::None || self.border_beam_enabled {
            out.push_str("\n// L3 NodeDecorations 三层特效链式修饰\nlet decorated = container\n    .surface(style)\n");
            if self.soft_ui_enabled {
                out.push_str(&format!(
                    "    .effect(UiEffect::SoftUiDualShadow {{ highlight_strength: {:.2}, inset_mode: {}, depth: {:.2} }})\n",
                    self.soft_ui_highlight, self.soft_ui_inset, self.soft_ui_depth
                ));
            }
            match self.backdrop_mode {
                SurfaceBackdropMode::None => {}
                SurfaceBackdropMode::BackdropBlur => {
                    out.push_str(&format!(
                        "    .effect(UiEffect::BackdropBlur {{ radius: {:.1}, saturation: {:.2}, tint: None }})\n",
                        self.backdrop_blur_radius, self.backdrop_saturation
                    ));
                }
                SurfaceBackdropMode::GlassRefraction => {
                    out.push_str(&format!(
                        "    .effect(UiEffect::GlassRefraction {{ blur_radius: {:.1}, refract_strength: {:.2}, edge_thickness: 20.0, dispersion: {:.2}, specular_intensity: 0.85 }})\n",
                        self.backdrop_blur_radius.min(18.0),
                        self.glass_refraction,
                        self.glass_dispersion
                    ));
                }
            }
            if self.border_beam_enabled {
                out.push_str(&format!(
                    "    .effect(UiEffect::BorderBeam {{ color_from: Color32::from_rgb(56, 189, 248), color_to: Color32::from_rgb(168, 85, 247), speed_rps: {:.2}, width_px: {:.1}, tail_ratio: {:.2} }})\n",
                    self.border_beam_speed, self.border_beam_width, self.border_beam_tail
                ));
            }
            if self.group_opacity < 0.995 {
                out.push_str(&format!(
                    "    .effect(UiEffect::GroupOpacity({:.2}))\n",
                    self.group_opacity
                ));
            }
            out.push_str(&format!("    .concentric_padding({:.0});\n", self.padding));
        }
        out
    }

    pub fn to_json_string(&self) -> String {
        self.style.to_json_string()
    }

    /// 生成可直接粘贴到 `.eui.xml` 的声明式属性糖代码片段。
    pub fn to_xml_snippet(&self) -> String {
        let surface_token = match self.backdrop_mode {
            SurfaceBackdropMode::BackdropBlur | SurfaceBackdropMode::GlassRefraction => "glass",
            SurfaceBackdropMode::None => {
                if self.style.radii.tl >= 22.0 {
                    "elevated"
                } else {
                    "card"
                }
            }
        };
        let mut effects = Vec::new();
        if self.soft_ui_enabled {
            if self.soft_ui_inset {
                effects.push(format!(
                    "soft-ui-inset({:.2}, {:.2})",
                    self.soft_ui_highlight, self.soft_ui_depth
                ));
            } else {
                effects.push(format!(
                    "soft-ui({:.2}, {:.2})",
                    self.soft_ui_highlight, self.soft_ui_depth
                ));
            }
        }
        match self.backdrop_mode {
            SurfaceBackdropMode::None => {}
            SurfaceBackdropMode::BackdropBlur => {
                effects.push(format!(
                    "backdrop-blur({:.0}, {:.2})",
                    self.backdrop_blur_radius, self.backdrop_saturation
                ));
            }
            SurfaceBackdropMode::GlassRefraction => {
                effects.push(format!(
                    "glass-refraction({:.0}, {:.2}, 20, {:.2})",
                    self.backdrop_blur_radius.min(18.0),
                    self.glass_refraction,
                    self.glass_dispersion
                ));
            }
        }
        if self.border_beam_enabled {
            effects.push(format!(
                "border-beam(#38bdf8, #a855f7, {:.2}, {:.1}, {:.2})",
                self.border_beam_speed, self.border_beam_width, self.border_beam_tail
            ));
        }
        if self.group_opacity < 0.995 {
            effects.push(format!("opacity({:.2})", self.group_opacity));
        }

        let effect_attr = if effects.is_empty() {
            String::new()
        } else {
            format!(" effect=\"{}\"", effects.join(", "))
        };
        format!(
            "<Column surface=\"{surface_token}\"{effect_attr} concentric-padding=\"{:.0}\">\n  <Label text=\"{}\"/>\n</Column>",
            self.padding, self.active_preset_title
        )
    }

    pub fn push_to_view_model(&self, vm: &mut BTreeMap<String, UiValue>) {
        let r = self.style.radii;
        let inner = r.concentric_inset(self.padding);

        vm.insert(
            "demo.surface.tier_badge".into(),
            UiValue::Text(self.active_tier_badge().to_owned()),
        );
        let ez_mode = if self.telemetry.gpu_early_z_active {
            "GPU"
        } else {
            "SEG"
        };
        vm.insert(
            "demo.surface.telemetry_pass".into(),
            UiValue::Text(format!(
                "{ez_mode} · P1:{} · P2:{}△",
                self.telemetry.opaque_quad_count, self.telemetry.transparent_tris
            )),
        );
        vm.insert(
            "demo.surface.telemetry_batches".into(),
            UiValue::Text(format!(
                "Sf:{} · Beam:{} · Clip:{}",
                self.telemetry.surface_count,
                self.telemetry.border_beam_count,
                self.telemetry.fully_clipped_opaque_quads
            )),
        );
        vm.insert(
            "demo.surface.telemetry_ir".into(),
            UiValue::Text(format!(
                "{} · {:.1}ms",
                self.active_pipeline_summary(),
                self.telemetry.frame_ms
            )),
        );

        // Class A / B / C Three-Tier Effect Controls
        vm.insert(
            "demo.surface.soft_ui_en".into(),
            UiValue::Bool(self.soft_ui_enabled),
        );
        vm.insert(
            "demo.surface.soft_ui_inset".into(),
            UiValue::Bool(self.soft_ui_inset),
        );
        vm.insert(
            "demo.surface.soft_ui_hi".into(),
            UiValue::Number((self.soft_ui_highlight * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.soft_ui_hi_val".into(),
            UiValue::Text(format!("{:.0}%", self.soft_ui_highlight * 100.0)),
        );
        vm.insert(
            "demo.surface.soft_ui_depth".into(),
            UiValue::Number((self.soft_ui_depth * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.soft_ui_depth_val".into(),
            UiValue::Text(format!("{:.0}%", self.soft_ui_depth * 100.0)),
        );
        vm.insert(
            "demo.surface.backdrop_blur".into(),
            UiValue::Number(self.backdrop_blur_radius as f64),
        );
        vm.insert(
            "demo.surface.backdrop_blur_val".into(),
            UiValue::Text(format!("{:.0} px", self.backdrop_blur_radius)),
        );
        vm.insert(
            "demo.surface.glass_refract".into(),
            UiValue::Number((self.glass_refraction * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.glass_refract_val".into(),
            UiValue::Text(format!("{:.0}%", self.glass_refraction * 100.0)),
        );
        vm.insert(
            "demo.surface.beam_en".into(),
            UiValue::Bool(self.border_beam_enabled),
        );
        vm.insert(
            "demo.surface.beam_speed".into(),
            UiValue::Number((self.border_beam_speed * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.beam_speed_val".into(),
            UiValue::Text(format!("{:.2} rps", self.border_beam_speed)),
        );
        vm.insert(
            "demo.surface.beam_width".into(),
            UiValue::Number((self.border_beam_width * 10.0) as f64),
        );
        vm.insert(
            "demo.surface.beam_width_val".into(),
            UiValue::Text(format!("{:.1} px", self.border_beam_width)),
        );
        vm.insert(
            "demo.surface.group_opacity".into(),
            UiValue::Number((self.group_opacity * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.group_opacity_val".into(),
            UiValue::Text(format!("{:.0}%", self.group_opacity * 100.0)),
        );

        vm.insert("demo.surface.lock_radii".into(), UiValue::Bool(self.lock_radii));
        vm.insert(
            "demo.surface.concentric".into(),
            UiValue::Bool(self.concentric_preview),
        );
        vm.insert(
            "demo.surface.padding".into(),
            UiValue::Number(self.padding as f64),
        );
        vm.insert(
            "demo.surface.padding_val".into(),
            UiValue::Text(format!("{:.0} px", self.padding)),
        );
        vm.insert(
            "demo.surface.concentric_readout".into(),
            UiValue::Text(format!(
                "[{:.0}, {:.0}, {:.0}, {:.0}] px",
                inner.tl, inner.tr, inner.br, inner.bl
            )),
        );

        vm.insert("demo.surface.r_tl".into(), UiValue::Number(r.tl as f64));
        vm.insert("demo.surface.r_tr".into(), UiValue::Number(r.tr as f64));
        vm.insert("demo.surface.r_br".into(), UiValue::Number(r.br as f64));
        vm.insert("demo.surface.r_bl".into(), UiValue::Number(r.bl as f64));
        vm.insert(
            "demo.surface.r_tl_val".into(),
            UiValue::Text(format!("{:.0} px", r.tl)),
        );
        vm.insert(
            "demo.surface.r_tr_val".into(),
            UiValue::Text(format!("{:.0} px", r.tr)),
        );
        vm.insert(
            "demo.surface.r_br_val".into(),
            UiValue::Text(format!("{:.0} px", r.br)),
        );
        vm.insert(
            "demo.surface.r_bl_val".into(),
            UiValue::Text(format!("{:.0} px", r.bl)),
        );

        vm.insert(
            "demo.surface.squircle".into(),
            UiValue::Number((self.style.squircle * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.squircle_val".into(),
            UiValue::Text(format!("{:.2}", self.style.squircle)),
        );

        // Stroke & Hairline
        vm.insert(
            "demo.surface.stroke_w".into(),
            UiValue::Number(self.style.stroke.width as f64),
        );
        vm.insert(
            "demo.surface.stroke_w_val".into(),
            UiValue::Text(format!("{:.1} px", self.style.stroke.width)),
        );
        vm.insert(
            "demo.surface.stroke_grad".into(),
            UiValue::Number((self.style.stroke.gradient_strength * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.stroke_grad_val".into(),
            UiValue::Text(format!("{:.0}%", self.style.stroke.gradient_strength * 100.0)),
        );
        vm.insert(
            "demo.surface.hairline".into(),
            UiValue::Number((self.style.inner_glow.hairline_strength * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.hairline_val".into(),
            UiValue::Text(format!(
                "{:.0}%",
                self.style.inner_glow.hairline_strength * 100.0
            )),
        );

        // Inner glow
        vm.insert(
            "demo.surface.ig_int".into(),
            UiValue::Number((self.style.inner_glow.intensity * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.ig_int_val".into(),
            UiValue::Text(format!("{:.0}%", self.style.inner_glow.intensity * 100.0)),
        );
        vm.insert(
            "demo.surface.ig_spread".into(),
            UiValue::Number(self.style.inner_glow.spread_px as f64),
        );
        vm.insert(
            "demo.surface.ig_spread_val".into(),
            UiValue::Text(format!("{:.0} px", self.style.inner_glow.spread_px)),
        );
        vm.insert(
            "demo.surface.ig_angle".into(),
            UiValue::Number(self.style.inner_glow.light_angle_deg as f64),
        );
        vm.insert(
            "demo.surface.ig_angle_val".into(),
            UiValue::Text(format!("{:.0}°", self.style.inner_glow.light_angle_deg)),
        );
        vm.insert(
            "demo.surface.ig_warmth".into(),
            UiValue::Number((self.style.inner_glow.warmth * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.ig_warmth_val".into(),
            UiValue::Text(format!("{:+.0}", self.style.inner_glow.warmth * 100.0)),
        );

        // Outer glow
        vm.insert(
            "demo.surface.og_int".into(),
            UiValue::Number((self.style.outer_glow.intensity * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.og_int_val".into(),
            UiValue::Text(format!("{:.0}%", self.style.outer_glow.intensity * 100.0)),
        );
        vm.insert(
            "demo.surface.og_spread".into(),
            UiValue::Number(self.style.outer_glow.radius_px as f64),
        );
        vm.insert(
            "demo.surface.og_spread_val".into(),
            UiValue::Text(format!("{:.0} px", self.style.outer_glow.radius_px)),
        );

        // Shadow & Dither
        vm.insert(
            "demo.surface.shadow_en".into(),
            UiValue::Bool(self.shadow_enabled),
        );
        vm.insert(
            "demo.surface.shadow_legacy".into(),
            UiValue::Bool(self.style.shadow.legacy_hard_mode),
        );
        vm.insert(
            "demo.surface.shadow_ambient_tint".into(),
            UiValue::Bool(self.ambient_tint_enabled),
        );
        vm.insert(
            "demo.surface.shadow_key_op".into(),
            UiValue::Number((self.style.shadow.strength * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.shadow_key_op_val".into(),
            UiValue::Text(format!("{:.0}%", self.style.shadow.strength * 100.0)),
        );
        vm.insert(
            "demo.surface.shadow_key_blur".into(),
            UiValue::Number(self.style.shadow.blur_radius as f64),
        );
        vm.insert(
            "demo.surface.shadow_key_blur_val".into(),
            UiValue::Text(format!("{:.0} px", self.style.shadow.blur_radius)),
        );
        vm.insert(
            "demo.surface.shadow_key_x".into(),
            UiValue::Number(self.style.shadow.offset[0] as f64),
        );
        vm.insert(
            "demo.surface.shadow_key_x_val".into(),
            UiValue::Text(format!("{:+.0} px", self.style.shadow.offset[0])),
        );
        vm.insert(
            "demo.surface.shadow_key_y".into(),
            UiValue::Number(self.style.shadow.offset[1] as f64),
        );
        vm.insert(
            "demo.surface.shadow_key_y_val".into(),
            UiValue::Text(format!("{:+.0} px", self.style.shadow.offset[1])),
        );
        vm.insert(
            "demo.surface.shadow_tint_mix".into(),
            UiValue::Number((self.style.shadow.ambient_tint_mix * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.shadow_tint_mix_val".into(),
            UiValue::Text(format!(
                "{:.0}%",
                self.style.shadow.ambient_tint_mix * 100.0
            )),
        );
        vm.insert(
            "demo.surface.dither".into(),
            UiValue::Number((self.style.dither_strength * 1000.0) as f64),
        );
        vm.insert(
            "demo.surface.dither_val".into(),
            UiValue::Text(format!("{:.3}", self.style.dither_strength)),
        );
    }

    pub fn pull_from_view_model(&mut self, vm: &BTreeMap<String, UiValue>) -> bool {
        let mut dirty = false;
        let read_f32 = |key: &str, cur: f32| -> Option<f32> {
            match vm.get(key) {
                Some(UiValue::Number(n)) if (*n as f32 - cur).abs() > 1e-4 => Some(*n as f32),
                _ => None,
            }
        };
        let read_bool = |key: &str, cur: bool| -> Option<bool> {
            match vm.get(key) {
                Some(UiValue::Bool(b)) if *b != cur => Some(*b),
                _ => None,
            }
        };

        // Three-Tier Effects
        let mut soft_ui_en_changed = false;
        if let Some(b) = read_bool("demo.surface.soft_ui_en", self.soft_ui_enabled) {
            self.soft_ui_enabled = b;
            soft_ui_en_changed = true;
            dirty = true;
        }
        if let Some(b) = read_bool("demo.surface.soft_ui_inset", self.soft_ui_inset) {
            self.soft_ui_inset = b;
            if b && !soft_ui_en_changed {
                self.soft_ui_enabled = true;
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.soft_ui_hi", self.soft_ui_highlight * 100.0) {
            self.soft_ui_highlight = (v / 100.0).clamp(0.0, 1.5);
            if !soft_ui_en_changed && self.soft_ui_highlight > 0.01 {
                self.soft_ui_enabled = true;
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.soft_ui_depth", self.soft_ui_depth * 100.0) {
            self.soft_ui_depth = (v / 100.0).clamp(0.0, 1.5);
            if !soft_ui_en_changed && self.soft_ui_depth > 0.01 {
                self.soft_ui_enabled = true;
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.backdrop_blur", self.backdrop_blur_radius) {
            self.backdrop_blur_radius = v.clamp(2.0, 48.0);
            if self.backdrop_mode == SurfaceBackdropMode::None {
                self.backdrop_mode = SurfaceBackdropMode::BackdropBlur;
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.glass_refract", self.glass_refraction * 100.0) {
            self.glass_refraction = (v / 100.0).clamp(0.0, 1.0);
            if self.glass_refraction > 0.01 && self.backdrop_mode != SurfaceBackdropMode::GlassRefraction {
                self.backdrop_mode = SurfaceBackdropMode::GlassRefraction;
            }
            dirty = true;
        }
        let mut beam_en_changed = false;
        if let Some(b) = read_bool("demo.surface.beam_en", self.border_beam_enabled) {
            self.border_beam_enabled = b;
            beam_en_changed = true;
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.beam_speed", self.border_beam_speed * 100.0) {
            self.border_beam_speed = (v / 100.0).clamp(0.05, 1.5);
            if !beam_en_changed {
                self.border_beam_enabled = true;
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.beam_width", self.border_beam_width * 10.0) {
            self.border_beam_width = (v / 10.0).clamp(1.0, 6.0);
            if !beam_en_changed {
                self.border_beam_enabled = true;
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.group_opacity", self.group_opacity * 100.0) {
            self.group_opacity = (v / 100.0).clamp(0.2, 1.0);
            dirty = true;
        }

        let mut lock_radii_changed = false;
        if let Some(b) = read_bool("demo.surface.lock_radii", self.lock_radii) {
            self.lock_radii = b;
            lock_radii_changed = true;
            if b {
                let v = self.style.radii.tl;
                self.style.radii = SurfaceCornerRadii::all(v);
            }
            dirty = true;
        }
        if let Some(b) = read_bool("demo.surface.concentric", self.concentric_preview) {
            self.concentric_preview = b;
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.padding", self.padding) {
            self.padding = v.clamp(0.0, 48.0);
            dirty = true;
        }

        if !lock_radii_changed {
            let prev_r = self.style.radii;
            let new_tl = read_f32("demo.surface.r_tl", prev_r.tl);
            let new_tr = read_f32("demo.surface.r_tr", prev_r.tr);
            let new_br = read_f32("demo.surface.r_br", prev_r.br);
            let new_bl = read_f32("demo.surface.r_bl", prev_r.bl);
            if self.lock_radii {
                if let Some(v) = new_tl.or(new_tr).or(new_br).or(new_bl) {
                    self.style.radii = SurfaceCornerRadii::all(v.clamp(0.0, 96.0));
                    dirty = true;
                }
            } else {
                if let Some(v) = new_tl {
                    self.style.radii.tl = v.clamp(0.0, 96.0);
                    dirty = true;
                }
                if let Some(v) = new_tr {
                    self.style.radii.tr = v.clamp(0.0, 96.0);
                    dirty = true;
                }
                if let Some(v) = new_br {
                    self.style.radii.br = v.clamp(0.0, 96.0);
                    dirty = true;
                }
                if let Some(v) = new_bl {
                    self.style.radii.bl = v.clamp(0.0, 96.0);
                    dirty = true;
                }
            }
        }

        if let Some(v) = read_f32("demo.surface.squircle", self.style.squircle * 100.0) {
            self.style.squircle = (v / 100.0).clamp(0.0, 1.0);
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.stroke_w", self.style.stroke.width) {
            self.style.stroke.width = v.clamp(0.0, 16.0);
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.stroke_grad",
            self.style.stroke.gradient_strength * 100.0,
        ) {
            self.style.stroke.gradient_strength = (v / 100.0).clamp(0.0, 1.0);
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.hairline",
            self.style.inner_glow.hairline_strength * 100.0,
        ) {
            self.style.inner_glow.hairline_strength = (v / 100.0).clamp(0.0, 1.5);
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.ig_int",
            self.style.inner_glow.intensity * 100.0,
        ) {
            self.style.inner_glow.intensity = (v / 100.0).clamp(0.0, 1.5);
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.ig_spread", self.style.inner_glow.spread_px) {
            self.style.inner_glow.spread_px = v.clamp(1.0, 64.0);
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.ig_angle",
            self.style.inner_glow.light_angle_deg,
        ) {
            self.style.inner_glow.light_angle_deg = v.clamp(0.0, 360.0);
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.ig_warmth",
            self.style.inner_glow.warmth * 100.0,
        ) {
            self.style.inner_glow.warmth = (v / 100.0).clamp(-1.0, 1.0);
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.og_int",
            self.style.outer_glow.intensity * 100.0,
        ) {
            self.style.outer_glow.intensity = (v / 100.0).clamp(0.0, 1.5);
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.og_spread", self.style.outer_glow.radius_px) {
            self.style.outer_glow.radius_px = v.clamp(2.0, 80.0);
            dirty = true;
        }

        let mut shadow_en_changed = false;
        if let Some(b) = read_bool("demo.surface.shadow_en", self.shadow_enabled) {
            self.shadow_enabled = b;
            shadow_en_changed = true;
            if b {
                self.style.shadow.strength = self.saved_shadow_strength.max(0.25);
            } else {
                if self.style.shadow.strength > 0.01 {
                    self.saved_shadow_strength = self.style.shadow.strength;
                }
                self.style.shadow.strength = 0.0;
            }
            dirty = true;
        }
        if let Some(b) = read_bool(
            "demo.surface.shadow_legacy",
            self.style.shadow.legacy_hard_mode,
        ) {
            self.style.shadow.legacy_hard_mode = b;
            dirty = true;
        }
        let mut ambient_tint_changed = false;
        if let Some(b) = read_bool(
            "demo.surface.shadow_ambient_tint",
            self.ambient_tint_enabled,
        ) {
            self.ambient_tint_enabled = b;
            ambient_tint_changed = true;
            self.sync_ambient_color();
            dirty = true;
        }
        if !shadow_en_changed
            && let Some(v) = read_f32(
                "demo.surface.shadow_key_op",
                self.style.shadow.strength * 100.0,
            )
        {
            self.style.shadow.strength = (v / 100.0).clamp(0.0, 1.5);
            if self.style.shadow.strength > 0.01 {
                self.saved_shadow_strength = self.style.shadow.strength;
                self.shadow_enabled = true;
            } else {
                self.shadow_enabled = false;
            }
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.shadow_key_blur",
            self.style.shadow.blur_radius,
        ) {
            self.style.shadow.blur_radius = v.clamp(2.0, 80.0);
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.shadow_key_x", self.style.shadow.offset[0]) {
            self.style.shadow.offset[0] = v.clamp(-24.0, 24.0);
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.shadow_key_y", self.style.shadow.offset[1]) {
            self.style.shadow.offset[1] = v.clamp(-24.0, 48.0);
            dirty = true;
        }
        if !ambient_tint_changed
            && let Some(v) = read_f32(
                "demo.surface.shadow_tint_mix",
                self.style.shadow.ambient_tint_mix * 100.0,
            )
        {
            self.style.shadow.ambient_tint_mix = (v / 100.0).clamp(0.0, 1.0);
            self.ambient_tint_enabled = self.style.shadow.ambient_tint_mix > 0.01;
            if self.ambient_tint_enabled {
                self.style.shadow.ambient_rgb = self.background.ambient_shadow_rgb();
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.dither", self.style.dither_strength * 1000.0) {
            self.style.dither_strength = (v / 1000.0).clamp(0.0, 0.04);
            dirty = true;
        }

        dirty
    }
}

/// 2×3 三层材质矩阵展墙条目定义。
struct GalleryCardSpec {
    preset_key: &'static str,
    tier_tag: &'static str,
    title: &'static str,
    subtitle: &'static str,
    is_light_card: bool,
    decorations: NodeDecorations,
}

fn build_gallery_specs() -> [GalleryCardSpec; 6] {
    let obsidian_dec = NodeDecorations::empty()
        .with_surface(preset_obsidian_style())
        .with_concentric_padding(14.0);

    let soft_convex_dec = NodeDecorations::empty()
        .with_surface(preset_soft_ui_style(false))
        .with_effect(UiEffect::SoftUiDualShadow {
            highlight_strength: 0.90,
            inset_mode: false,
            depth: 0.85,
        })
        .with_concentric_padding(14.0);

    let soft_inset_dec = NodeDecorations::empty()
        .with_surface(preset_soft_ui_style(true))
        .with_effect(UiEffect::SoftUiDualShadow {
            highlight_strength: 0.84,
            inset_mode: true,
            depth: 0.82,
        })
        .with_concentric_padding(14.0);

    let frosted_dec = NodeDecorations::empty()
        .with_surface(preset_frosted_glass_style())
        .with_effect(UiEffect::BackdropBlur {
            radius: 22.0,
            saturation: 1.38,
            tint: None,
        })
        .with_concentric_padding(14.0);

    let liquid_dec = NodeDecorations::empty()
        .with_surface(preset_liquid_glass_style())
        .with_effect(UiEffect::GlassRefraction {
            blur_radius: 12.0,
            refract_strength: 0.65,
            edge_thickness: 18.0,
            dispersion: 0.48,
            specular_intensity: 0.85,
        })
        .with_concentric_padding(14.0);

    let beam_dec = NodeDecorations::empty()
        .with_surface(preset_border_beam_style())
        .with_effect(UiEffect::BorderBeam {
            color_from: Color32::from_rgb(56, 189, 248),
            color_to: Color32::from_rgb(168, 85, 247),
            speed_rps: 0.38,
            width_px: 2.2,
            tail_ratio: 0.34,
        })
        .with_concentric_padding(14.0);

    [
        GalleryCardSpec {
            preset_key: "eui_dark",
            tier_tag: "CLASS A · 0 RT",
            title: "曜石精密 Obsidian",
            subtitle: "渐变描边 · 1px 发丝线 · erf() 阴影",
            is_light_card: false,
            decorations: obsidian_dec,
        },
        GalleryCardSpec {
            preset_key: "soft_convex",
            tier_tag: "CLASS A · SOFT UI",
            title: "新拟态凸起 Convex",
            subtitle: "SoftUiDualShadow 双光源凸起",
            is_light_card: true,
            decorations: soft_convex_dec,
        },
        GalleryCardSpec {
            preset_key: "soft_inset",
            tier_tag: "CLASS A · SOFT UI",
            title: "新拟态凹槽 Inset",
            subtitle: "SoftUiDualShadow 凹陷内压槽",
            is_light_card: true,
            decorations: soft_inset_dec,
        },
        GalleryCardSpec {
            preset_key: "frosted_glass",
            tier_tag: "CLASS B · O(1) KAWASE",
            title: "霜雾毛玻璃 Frosted",
            subtitle: "BackdropBlur · 同层共享 1 次抓帧",
            is_light_card: false,
            decorations: frosted_dec,
        },
        GalleryCardSpec {
            preset_key: "liquid_glass",
            tier_tag: "CLASS B · REFRACT",
            title: "液态折射 Liquid Glass",
            subtitle: "GlassRefraction · 边缘折射色散",
            is_light_card: false,
            decorations: liquid_dec,
        },
        GalleryCardSpec {
            preset_key: "border_beam",
            tier_tag: "CLASS C · 80B BEAM",
            title: "流光聚焦 BorderBeam",
            subtitle: "稀疏 80B 独立叠加 Batch 实时扫光",
            is_light_card: false,
            decorations: beam_dec,
        },
    ]
}

struct StageBgTextures {
    width: u32,
    height: u32,
    obsidian: Arc<[u8]>,
    warm_paper: Arc<[u8]>,
    grid_stage: Arc<[u8]>,
    soft_aurora: Arc<[u8]>,
}

impl StageBgTextures {
    fn build() -> Self {
        let width: u32 = 320;
        let height: u32 = 200;
        Self {
            width,
            height,
            obsidian: Self::rasterize(width, height, SurfaceLabBackground::Obsidian),
            warm_paper: Self::rasterize(width, height, SurfaceLabBackground::WarmPaper),
            grid_stage: Self::rasterize(width, height, SurfaceLabBackground::GridStage),
            soft_aurora: Self::rasterize(width, height, SurfaceLabBackground::SoftAurora),
        }
    }

    #[inline]
    fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
        let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    #[inline]
    fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    }

    #[inline]
    fn ign(x: f32, y: f32) -> f32 {
        let dot = x * 0.067_110_56 + y * 0.005_837_15;
        ((52.982_92 * dot.fract()).fract()) - 0.5
    }

    fn rasterize(width: u32, height: u32, bg: SurfaceLabBackground) -> Arc<[u8]> {
        let mut data = vec![0u8; (width * height * 4) as usize];
        let wf = width as f32;
        let hf = height as f32;
        let aspect = wf / hf;

        for y in 0..height {
            let v = (y as f32 + 0.5) / hf;
            for x in 0..width {
                let u = (x as f32 + 0.5) / wf;
                let rgb = match bg {
                    SurfaceLabBackground::Obsidian => {
                        let base = Self::mix3([0.048, 0.056, 0.088], [0.024, 0.028, 0.048], v);
                        let dx = (u - 0.50) * aspect;
                        let dy = v - 0.28;
                        let r = (dx * dx + dy * dy).sqrt();
                        let glow = (1.0 - Self::smoothstep(0.0, 0.92, r)) * 0.22;
                        let dx2 = (u - 0.78) * aspect;
                        let dy2 = v - 0.74;
                        let r2 = (dx2 * dx2 + dy2 * dy2).sqrt();
                        let glow2 = (1.0 - Self::smoothstep(0.0, 0.72, r2)) * 0.14;
                        [
                            base[0] + glow * 0.28 + glow2 * 0.36,
                            base[1] + glow * 0.48 + glow2 * 0.18,
                            base[2] + glow * 0.96 + glow2 * 0.78,
                        ]
                    }
                    SurfaceLabBackground::WarmPaper => {
                        let base = Self::mix3([0.958, 0.946, 0.925], [0.918, 0.902, 0.875], v);
                        let dx = (u - 0.48) * aspect;
                        let dy = v - 0.34;
                        let r = (dx * dx + dy * dy).sqrt();
                        let lift = (1.0 - Self::smoothstep(0.0, 0.88, r)) * 0.042;
                        [base[0] + lift, base[1] + lift * 0.95, base[2] + lift * 0.85]
                    }
                    SurfaceLabBackground::GridStage => {
                        let base = Self::mix3([0.058, 0.072, 0.114], [0.032, 0.040, 0.068], v);
                        let dx = (u - 0.5) * aspect;
                        let dy = v - 0.45;
                        let r = (dx * dx + dy * dy).sqrt();
                        let glow = (1.0 - Self::smoothstep(0.0, 0.82, r)) * 0.14;
                        [base[0] + glow * 0.25, base[1] + glow * 0.46, base[2] + glow * 0.88]
                    }
                    SurfaceLabBackground::SoftAurora => {
                        let base = Self::mix3([0.045, 0.062, 0.118], [0.028, 0.036, 0.078], v);
                        let d1 = (((u - 0.24) * aspect).powi(2) + (v - 0.28).powi(2)).sqrt();
                        let g1 = (1.0 - Self::smoothstep(0.0, 0.75, d1)) * 0.46;
                        let d2 = (((u - 0.76) * aspect).powi(2) + (v - 0.34).powi(2)).sqrt();
                        let g2 = (1.0 - Self::smoothstep(0.0, 0.78, d2)) * 0.42;
                        let d3 = (((u - 0.50) * aspect).powi(2) + (v - 0.80).powi(2)).sqrt();
                        let g3 = (1.0 - Self::smoothstep(0.0, 0.72, d3)) * 0.34;
                        [
                            base[0] + g1 * 0.16 + g2 * 0.62 + g3 * 0.24,
                            base[1] + g1 * 0.74 + g2 * 0.24 + g3 * 0.56,
                            base[2] + g1 * 0.88 + g2 * 0.94 + g3 * 0.84,
                        ]
                    }
                    SurfaceLabBackground::TransparentCheckerboard => [0.9, 0.9, 0.9],
                };
                let dither = Self::ign(x as f32, y as f32) / 255.0;
                let idx = ((y * width + x) * 4) as usize;
                data[idx] = ((rgb[0] + dither).clamp(0.0, 1.0) * 255.0).round() as u8;
                data[idx + 1] = ((rgb[1] + dither).clamp(0.0, 1.0) * 255.0).round() as u8;
                data[idx + 2] = ((rgb[2] + dither).clamp(0.0, 1.0) * 255.0).round() as u8;
                data[idx + 3] = 255;
            }
        }
        Arc::from(data)
    }
}

/// EUI Studio 中栏实时渲染舞台：支持 Hero 精调舞台与 2×3 三层材质矩阵展墙。
pub struct StudioSurfaceStage {
    id: WidgetId,
    bounds: Rect,
    state: SurfaceLabState,
    surface: Surface,
    motion_theme: MotionTheme,
    bg_textures: StageBgTextures,
    gallery_specs: [GalleryCardSpec; 6],
    gallery_surfaces: [Surface; 6],
    gallery_rects: [Rect; 6],
    hovered_gallery_idx: Option<usize>,
    pending_gallery_preset: Option<&'static str>,
    drag_offset: Vec2,
    dragging: bool,
    drag_start_pointer: Vec2,
    drag_start_offset: Vec2,
    surface_hovered: bool,
    surface_pressed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl StudioSurfaceStage {
    pub fn new() -> Self {
        let state = SurfaceLabState::default();
        let mut surface = Surface::new()
            .with_style(state.style)
            .with_padding(state.padding)
            .with_label(state.active_preset_title.clone());
        surface.set_concentric_preview(state.concentric_preview);
        surface.set_forced_state(state.forced_state);
        let gallery_specs = build_gallery_specs();
        let gallery_surfaces = std::array::from_fn(|idx| {
            let spec = &gallery_specs[idx];
            Surface::new()
                .with_style(spec.decorations.surface.unwrap_or_default())
                .with_padding(14.0)
                .with_label(spec.title)
        });
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(640.0, 480.0)),
            state,
            surface,
            motion_theme: MotionTheme::default(),
            bg_textures: StageBgTextures::build(),
            gallery_specs,
            gallery_surfaces,
            gallery_rects: [Rect::from_min_max(Vec2::ZERO, Vec2::ZERO); 6],
            hovered_gallery_idx: None,
            pending_gallery_preset: None,
            drag_offset: Vec2::ZERO,
            dragging: false,
            drag_start_pointer: Vec2::ZERO,
            drag_start_offset: Vec2::ZERO,
            surface_hovered: false,
            surface_pressed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_state(&mut self, state: SurfaceLabState) {
        let mode_changed = self.state.stage_mode != state.stage_mode;
        self.state = state;
        self.surface.set_style(self.state.style);
        self.surface.set_padding(self.state.padding);
        self.surface
            .set_concentric_preview(self.state.concentric_preview);
        self.surface.set_forced_state(self.state.forced_state);
        self.surface
            .set_label(Some(self.state.active_preset_title.clone()));
        if mode_changed {
            self.layout_dirty = true;
        }
        self.dirty = true;
    }

    pub fn set_telemetry(&mut self, telemetry: SurfaceTelemetrySnapshot) {
        if self.state.telemetry != telemetry {
            self.state.telemetry = telemetry;
            self.dirty = true;
        }
    }

    /// 消费用户在 Gallery 展墙中点击的材质卡片预设键（供 `shell.rs` 同步检查器并切回 Hero）。
    pub fn take_pending_gallery_preset(&mut self) -> Option<&'static str> {
        self.pending_gallery_preset.take()
    }

    pub fn recenter(&mut self) {
        self.drag_offset = Vec2::ZERO;
        self.dragging = false;
        self.layout_stage_items();
        self.dirty = true;
    }

    pub fn surface(&self) -> &Surface {
        &self.surface
    }

    pub fn gallery_surfaces(&self) -> &[Surface; 6] {
        &self.gallery_surfaces
    }

    fn layout_stage_items(&mut self) {
        let size = self.bounds.size();
        // 1) Hero card centered with generous studio proportions
        let card_w = (size.x * 0.56).clamp(300.0, 470.0);
        let card_h = (size.y * 0.48).clamp(210.0, 300.0);
        let max_dx = ((size.x - card_w) * 0.45).max(0.0);
        let max_dy = ((size.y - card_h) * 0.40).max(0.0);
        self.drag_offset.x = self.drag_offset.x.clamp(-max_dx, max_dx);
        self.drag_offset.y = self.drag_offset.y.clamp(-max_dy, max_dy);
        let origin = Vec2::new(
            self.bounds.min.x + (size.x - card_w) * 0.5 + self.drag_offset.x,
            self.bounds.min.y + (size.y - card_h) * 0.5 + self.drag_offset.y,
        );
        self.surface.set_preferred_size(Vec2::new(card_w, card_h));
        self.surface.layout(origin, Vec2::new(card_w, card_h));

        // 2) 2x3 Gallery grid between top and bottom HUD pills
        let pad_x = 28.0_f32;
        let pad_top = 60.0_f32;
        let pad_bot = 60.0_f32;
        let gap_x = 20.0_f32;
        let gap_y = 20.0_f32;
        let cols = 3usize;
        let rows = 2usize;
        let avail_w = (size.x - pad_x * 2.0 - gap_x * (cols as f32 - 1.0)).max(240.0);
        let avail_h = (size.y - pad_top - pad_bot - gap_y * (rows as f32 - 1.0)).max(180.0);
        let cell_w = (avail_w / cols as f32).clamp(130.0, 270.0);
        let cell_h = (avail_h / rows as f32).clamp(110.0, 195.0);
        let grid_w = cell_w * cols as f32 + gap_x * (cols as f32 - 1.0);
        let grid_h = cell_h * rows as f32 + gap_y * (rows as f32 - 1.0);
        let start_x = self.bounds.min.x + (size.x - grid_w) * 0.5;
        let start_y = self.bounds.min.y + pad_top + ((size.y - pad_top - pad_bot - grid_h) * 0.5).max(0.0);

        for row in 0..rows {
            for col in 0..cols {
                let idx = row * cols + col;
                let x0 = start_x + col as f32 * (cell_w + gap_x);
                let y0 = start_y + row as f32 * (cell_h + gap_y);
                self.gallery_rects[idx] =
                    Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(x0 + cell_w, y0 + cell_h));
                let cell_size = Vec2::new(cell_w, cell_h);
                self.gallery_surfaces[idx].set_preferred_size(cell_size);
                self.gallery_surfaces[idx].layout(Vec2::new(x0, y0), cell_size);
            }
        }
    }

    fn draw_background(&self, renderer: &mut Renderer) {
        let r = self.bounds;
        let (w, h) = (self.bg_textures.width, self.bg_textures.height);
        match self.state.background {
            SurfaceLabBackground::Obsidian => {
                renderer.draw_raster(
                    &self.bg_textures.obsidian,
                    w,
                    h,
                    r,
                    Color32::from_rgb(255, 255, 255),
                );
            }
            SurfaceLabBackground::WarmPaper => {
                renderer.draw_raster(
                    &self.bg_textures.warm_paper,
                    w,
                    h,
                    r,
                    Color32::from_rgb(255, 255, 255),
                );
            }
            SurfaceLabBackground::GridStage => {
                renderer.draw_raster(
                    &self.bg_textures.grid_stage,
                    w,
                    h,
                    r,
                    Color32::from_rgb(255, 255, 255),
                );
                let minor = 32.0_f32;
                let minor_col = Color32::from_rgba_unmultiplied(120, 160, 230, 26);
                let major_col = Color32::from_rgba_unmultiplied(150, 195, 255, 52);
                let mut i = 0i32;
                let mut x = r.min.x;
                while x < r.max.x {
                    let col = if i % 4 == 0 { major_col } else { minor_col };
                    renderer.draw_rect(
                        Rect::from_min_max(Vec2::new(x, r.min.y), Vec2::new(x + 1.0, r.max.y)),
                        Some(col),
                        None,
                    );
                    x += minor;
                    i += 1;
                }
                let mut j = 0i32;
                let mut y = r.min.y;
                while y < r.max.y {
                    let col = if j % 4 == 0 { major_col } else { minor_col };
                    renderer.draw_rect(
                        Rect::from_min_max(Vec2::new(r.min.x, y), Vec2::new(r.max.x, y + 1.0)),
                        Some(col),
                        None,
                    );
                    y += minor;
                    j += 1;
                }
            }
            SurfaceLabBackground::SoftAurora => {
                renderer.draw_raster(
                    &self.bg_textures.soft_aurora,
                    w,
                    h,
                    r,
                    Color32::from_rgb(255, 255, 255),
                );
            }
            SurfaceLabBackground::TransparentCheckerboard => {
                let tile = 16.0_f32;
                let c_light = Color32::from_rgb(232, 236, 242);
                let c_dark = Color32::from_rgb(203, 210, 220);
                renderer.draw_rect(r, Some(c_light), None);
                let cols = (r.width() / tile).ceil().max(0.0) as usize;
                let rows = (r.height() / tile).ceil().max(0.0) as usize;
                for row in 0..rows {
                    for col in 0..cols {
                        if (row + col) % 2 == 1 {
                            let x0 = r.min.x + col as f32 * tile;
                            let y0 = r.min.y + row as f32 * tile;
                            let x1 = (x0 + tile).min(r.max.x);
                            let y1 = (y0 + tile).min(r.max.y);
                            renderer.draw_rect(
                                Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(x1, y1)),
                                Some(c_dark),
                                None,
                            );
                        }
                    }
                }
            }
        }
    }

    fn render_hero(&self, renderer: &mut Renderer) {
        let inst = self.surface.build_instance();
        let decorations = self.state.build_decorations();
        let group_id = self.id.as_u64_pair().0 as u32;

        // Animated effective bounds matching live Spring Motion scale + lift
        let sb = Rect::from_min_max(
            Vec2::new(inst.rect[0] - inst.rect[2], inst.rect[1] - inst.rect[3]),
            Vec2::new(inst.rect[0] + inst.rect[2], inst.rect[1] + inst.rect[3]),
        );

        let lum = (self.state.style.fill_color[0]
            + self.state.style.fill_color[1]
            + self.state.style.fill_color[2])
            * self.state.style.fill_color[3].max(0.45);
        let is_light_card = lum > 1.65
            || (self.state.background.is_light() && self.state.style.fill_color[3] < 0.45);

        let (text_col, sub_col, pill_bg, pill_border, inner_bg, inner_border, accent_col) =
            if is_light_card {
                (
                    Color32::from_rgba_unmultiplied(15, 23, 42, 235),
                    Color32::from_rgba_unmultiplied(71, 85, 105, 205),
                    Color32::from_rgba_unmultiplied(15, 23, 42, 16),
                    Color32::from_rgba_unmultiplied(15, 23, 42, 26),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 165),
                    Color32::from_rgba_unmultiplied(15, 23, 42, 22),
                    Color32::from_rgb(37, 99, 235),
                )
            } else {
                (
                    Color32::from_rgba_unmultiplied(244, 247, 252, 240),
                    Color32::from_rgba_unmultiplied(156, 173, 198, 215),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 34),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 13),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 26),
                    Color32::from_rgb(96, 165, 250),
                )
            };

        let op = (self.state.group_opacity * self.surface.motion_state().opacity_mul.value).clamp(0.0, 1.0);
        let fade = |c: Color32| -> Color32 {
            let [r, g, b, a] = c.to_rgba();
            Color32::from_rgba_unmultiplied(r, g, b, (f32::from(a) * op).round().clamp(0.0, 255.0) as u8)
        };
        let (text_col, sub_col, pill_bg, pill_border, inner_bg, inner_border, accent_col) = (
            fade(text_col),
            fade(sub_col),
            fade(pill_bg),
            fade(pill_border),
            fade(inner_bg),
            fade(inner_border),
            fade(accent_col),
        );
        let sleep_dot = fade(if self.surface.motion_state().is_sleeping() {
            Color32::from_rgb(52, 211, 153)
        } else {
            Color32::from_rgb(251, 191, 36)
        });

        render_decorated_surface(
            self.surface.bounds(),
            Some(inst),
            &decorations,
            renderer,
            true,
            group_id,
            |r| {
                let pad = self.state.padding.clamp(14.0, 28.0);
                let inner_r = self.state.style.radii.concentric_inset(pad);
                let content_x = sb.min.x + pad;
                let content_w = (sb.width() - pad * 2.0).max(120.0);

                // Row 1: Tier Badge Pill + Spring Status Dot
                let badge_rect = Rect::from_min_max(
                    Vec2::new(content_x, sb.min.y + pad),
                    Vec2::new(content_x + 148.0, sb.min.y + pad + 22.0),
                );
                r.draw_rounded_rect(
                    badge_rect,
                    CornerRadii::uniform(11.0),
                    Some(pill_bg),
                    Some(StrokeStyle::new(pill_border, 1.0)),
                );
                r.draw_rounded_rect(
                    Rect::from_min_max(
                        badge_rect.min + Vec2::new(8.0, 7.5),
                        badge_rect.min + Vec2::new(15.0, 14.5),
                    ),
                    CornerRadii::uniform(3.5),
                    Some(accent_col),
                    None,
                );
                r.draw_text(
                    badge_rect.min + Vec2::new(20.0, 4.5),
                    self.state.active_tier_badge(),
                    text_col,
                    10.5,
                    None,
                );

                // Top-right spring status dot
                let dot_x = sb.max.x - pad - 8.0;
                let dot_y = sb.min.y + pad + 7.0;
                r.draw_rounded_rect(
                    Rect::from_min_max(Vec2::new(dot_x, dot_y), Vec2::new(dot_x + 8.0, dot_y + 8.0)),
                    CornerRadii::uniform(4.0),
                    Some(sleep_dot),
                    None,
                );

                // Row 2: Hero Title & Subtitle
                r.draw_text(
                    Vec2::new(content_x + 2.0, sb.min.y + pad + 34.0),
                    &self.state.active_preset_title,
                    text_col,
                    17.0,
                    None,
                );
                r.draw_text(
                    Vec2::new(content_x + 2.0, sb.min.y + pad + 59.0),
                    "Single-Pass Analytic SDF · Early-Z Pass 1/2 · 96B Compact IR",
                    sub_col,
                    11.0,
                    None,
                );

                // Row 3: Concentric Nested Inner Metric Tiles (R_inner = max(R_outer - pad, 0))
                if self.state.concentric_preview {
                    let tile_h = 62.0_f32;
                    let tile_y0 = (sb.max.y - pad - tile_h).max(sb.min.y + pad + 84.0);
                    let tile_gap = 10.0_f32;
                    let tile_w = ((content_w - tile_gap) * 0.5).max(80.0);
                    let tile_radii = CornerRadii {
                        top_left: inner_r.tl.clamp(6.0, 22.0),
                        top_right: inner_r.tr.clamp(6.0, 22.0),
                        bottom_right: inner_r.br.clamp(6.0, 22.0),
                        bottom_left: inner_r.bl.clamp(6.0, 22.0),
                    };

                    let left_tile = Rect::from_min_max(
                        Vec2::new(content_x, tile_y0),
                        Vec2::new(content_x + tile_w, tile_y0 + tile_h),
                    );
                    let right_tile = Rect::from_min_max(
                        Vec2::new(content_x + tile_w + tile_gap, tile_y0),
                        Vec2::new(content_x + content_w, tile_y0 + tile_h),
                    );

                    r.draw_rounded_rect(
                        left_tile,
                        tile_radii,
                        Some(inner_bg),
                        Some(StrokeStyle::new(inner_border, 1.0)),
                    );
                    r.draw_text(
                        left_tile.min + Vec2::new(12.0, 10.0),
                        "CONCENTRIC R_IN",
                        sub_col,
                        9.5,
                        None,
                    );
                    let r_in_str = format!(
                        "{:.0} px  (Pad {:.0})",
                        inner_r.tl, self.state.padding
                    );
                    r.draw_text(
                        left_tile.min + Vec2::new(12.0, 29.0),
                        &r_in_str,
                        text_col,
                        13.0,
                        None,
                    );

                    r.draw_rounded_rect(
                        right_tile,
                        tile_radii,
                        Some(inner_bg),
                        Some(StrokeStyle::new(inner_border, 1.0)),
                    );
                    r.draw_text(
                        right_tile.min + Vec2::new(12.0, 10.0),
                        "ACTIVE PIPELINE",
                        sub_col,
                        9.5,
                        None,
                    );
                    r.draw_text(
                        right_tile.min + Vec2::new(12.0, 29.0),
                        self.state.active_pipeline_summary(),
                        accent_col,
                        12.5,
                        None,
                    );
                }
            },
        );
    }

    fn render_gallery(&self, renderer: &mut Renderer) {
        let items: Vec<(Rect, &NodeDecorations)> = self
            .gallery_rects
            .iter()
            .zip(self.gallery_specs.iter())
            .map(|(r, spec)| (*r, &spec.decorations))
            .collect();

        // Coalesce Class B sibling cards into 1 shared O(1) Dual Kawase backdrop capture!
        let backdrop_group_id = (self.id.as_u64_pair().0 as u32) ^ 0x5A3C_19F1;
        let group_plan = coalesce_backdrop_groups(&items, backdrop_group_id);
        if let Some(plan) = &group_plan {
            renderer.push_backdrop_snapshot(
                plan.group_id,
                plan.union_bounds,
                plan.max_blur_px,
                plan.need_sharp_src,
            );
        }
        let stage_is_light = self.state.background.is_light();

        for (idx, (rect, spec)) in self
            .gallery_rects
            .iter()
            .zip(self.gallery_specs.iter())
            .enumerate()
        {
            let is_member = group_plan
                .as_ref()
                .is_some_and(|p| p.member_indices.contains(&idx));
            let emit_snapshot = !is_member;
            let hovered = self.hovered_gallery_idx == Some(idx);
            let active = self.state.active_preset_key == spec.preset_key;
            let mut card_decorations = spec.decorations.clone();
            if let Some(surf) = card_decorations.surface.as_mut() {
                surf.shadow.is_light_theme = stage_is_light;
            }

            let (text_col, sub_col, pill_bg, accent) = if spec.is_light_card {
                (
                    Color32::from_rgba_unmultiplied(15, 23, 42, 235),
                    Color32::from_rgba_unmultiplied(71, 85, 105, 205),
                    Color32::from_rgba_unmultiplied(15, 23, 42, 16),
                    Color32::from_rgb(37, 99, 235),
                )
            } else {
                (
                    Color32::from_rgba_unmultiplied(244, 247, 252, 240),
                    Color32::from_rgba_unmultiplied(168, 184, 210, 215),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                    Color32::from_rgb(96, 165, 250),
                )
            };

            render_decorated_node(
                *rect,
                &card_decorations,
                renderer,
                emit_snapshot,
                backdrop_group_id,
                |r| {
                    let pad = 16.0;
                    // Tier pill
                    let pill = Rect::from_min_max(
                        rect.min + Vec2::new(pad, pad),
                        rect.min + Vec2::new(pad + 132.0, pad + 20.0),
                    );
                    r.draw_rounded_rect(pill, CornerRadii::uniform(10.0), Some(pill_bg), None);
                    r.draw_text(
                        pill.min + Vec2::new(8.0, 4.0),
                        spec.tier_tag,
                        accent,
                        9.5,
                        None,
                    );

                    // Title & Subtitle
                    r.draw_text(
                        rect.min + Vec2::new(pad, pad + 32.0),
                        spec.title,
                        text_col,
                        14.0,
                        None,
                    );
                    r.draw_text(
                        rect.min + Vec2::new(pad, pad + 54.0),
                        spec.subtitle,
                        sub_col,
                        10.5,
                        None,
                    );

                    // Footer hint
                    let hint = if hovered {
                        "点击载入 Hero 精调 →"
                    } else if active {
                        "● 当前激活材质"
                    } else {
                        "点击检视材质参数"
                    };
                    let hint_col = if hovered || active { accent } else { sub_col };
                    r.draw_text(
                        Vec2::new(rect.min.x + pad, rect.max.y - pad - 13.0),
                        hint,
                        hint_col,
                        10.5,
                        None,
                    );

                    if hovered || active {
                        let ring_col = if hovered {
                            Color32::from_rgba_unmultiplied(96, 165, 250, 210)
                        } else {
                            Color32::from_rgba_unmultiplied(56, 189, 248, 120)
                        };
                        r.draw_rounded_rect(
                            *rect,
                            CornerRadii::uniform(24.0),
                            None,
                            Some(StrokeStyle::new(ring_col, if hovered { 2.0 } else { 1.25 })),
                        );
                    }
                },
            );
        }
    }

    fn draw_hud(&self, renderer: &mut Renderer) {
        let is_light = self.state.background.is_light();
        let (pill_bg, pill_border, text_col, sleep_col, active_col) = if is_light {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 224),
                Color32::from_rgba_unmultiplied(15, 23, 42, 28),
                Color32::from_rgba_unmultiplied(30, 41, 59, 232),
                Color32::from_rgb(5, 150, 105),
                Color32::from_rgb(217, 119, 6),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(15, 23, 42, 196),
                Color32::from_rgba_unmultiplied(255, 255, 255, 30),
                Color32::from_rgba_unmultiplied(226, 232, 240, 236),
                Color32::from_rgb(52, 211, 153),
                Color32::from_rgb(251, 191, 36),
            )
        };
        let status_col = if self.surface.motion_state().is_sleeping() {
            sleep_col
        } else {
            active_col
        };

        let motion_name = match self.motion_theme.preset {
            MotionPreset::Tool => "利落 Tool",
            MotionPreset::Expressive => "灵动 Expressive",
            MotionPreset::Reduced => "减弱 Reduced",
        };
        let state_name = match self.state.forced_state {
            None => "AUTO",
            Some(SurfaceInteractionState::Rest) => "REST",
            Some(SurfaceInteractionState::Hover) => "HOVER",
            Some(SurfaceInteractionState::Active) => "ACTIVE",
            Some(SurfaceInteractionState::Focus) => "FOCUS",
            Some(SurfaceInteractionState::Disabled) => "DISABLED",
        };
        let mode_label = match self.state.stage_mode {
            SurfaceStageMode::Hero => "Hero 精调",
            SurfaceStageMode::Gallery => "三层矩阵 Gallery (O(1) 共享抓帧)",
        };

        let avail_w = (self.bounds.width() - 28.0).max(240.0);
        let top_w = avail_w.min(620.0);
        let top_hud = Rect::from_min_max(
            self.bounds.min + Vec2::new(14.0, 12.0),
            self.bounds.min + Vec2::new(14.0 + top_w, 40.0),
        );
        renderer.draw_rounded_rect(
            top_hud,
            CornerRadii::uniform(9.0),
            Some(pill_bg),
            Some(StrokeStyle::new(pill_border, 1.0)),
        );
        let top_text = format!(
            "{}  ·  {}  ·  状态: {}  ·  动效: {}  ·  {}",
            mode_label,
            self.state.background.label_zh(),
            state_name,
            motion_name,
            self.state.active_tier_badge()
        );
        renderer.draw_text(
            top_hud.min + Vec2::new(10.0, 8.0),
            &top_text,
            text_col,
            11.0,
            None,
        );

        let m = self.surface.motion_state();
        let sleep_label = if m.is_sleeping() {
            "SLEEPING (0%)"
        } else {
            "ACTIVE"
        };
        let t = self.state.telemetry;
        let bot_w = avail_w.min(720.0);
        let bottom_hud = Rect::from_min_max(
            Vec2::new(
                self.bounds.min.x + 14.0,
                (self.bounds.max.y - 40.0).max(self.bounds.min.y + 54.0),
            ),
            Vec2::new(
                self.bounds.min.x + 14.0 + bot_w,
                self.bounds.max.y - 12.0,
            ),
        );
        renderer.draw_rounded_rect(
            bottom_hud,
            CornerRadii::uniform(9.0),
            Some(pill_bg),
            Some(StrokeStyle::new(pill_border, 1.0)),
        );
        let bottom_text = format!(
            "Spring: {} ({:.3}x/{:.1}px)  ·  Early-Z P1:{} Opaque / P2:{}△  ·  Sf:{} · Beam:{} · Clip:{}",
            sleep_label,
            m.scale.value,
            m.lift_px.value,
            t.opaque_quad_count,
            t.transparent_tris,
            t.surface_count,
            t.border_beam_count,
            t.fully_clipped_opaque_quads
        );
        renderer.draw_text(
            bottom_hud.min + Vec2::new(10.0, 8.0),
            &bottom_text,
            status_col,
            11.0,
            None,
        );
    }
}

impl Default for StudioSurfaceStage {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for StudioSurfaceStage {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(560.0, 440.0)
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(Vec2::new(
            constraints.max.x.min(1280.0).max(380.0),
            constraints.max.y.min(920.0).max(360.0),
        ))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        self.layout_stage_items();
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty || self.surface.invalidation().needs_paint() {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.surface.mark_clean();
        for s in &mut self.gallery_surfaces {
            s.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        match self.state.stage_mode {
            SurfaceStageMode::Hero => visitor(&self.surface),
            SurfaceStageMode::Gallery => {
                for s in &self.gallery_surfaces {
                    visitor(s);
                }
            }
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        match self.state.stage_mode {
            SurfaceStageMode::Hero => visitor(&mut self.surface),
            SurfaceStageMode::Gallery => {
                for s in &mut self.gallery_surfaces {
                    visitor(s);
                }
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        let mut policy = WidgetPolicy::DEFAULT;
        policy.hit_test_behavior = HitTestBehavior::SelfAndChildren;
        let has_live_beam = self.state.border_beam_enabled
            || self.state.stage_mode == SurfaceStageMode::Gallery;
        policy.needs_frame = self.surface.widget_policy().needs_frame || has_live_beam;
        policy
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.motion_theme = theme.motion;
        self.surface.apply_theme(theme);
        self.dirty = true;
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        let contains = |r: Rect, pt: Vec2| {
            pt.x >= r.min.x && pt.x <= r.max.x && pt.y >= r.min.y && pt.y <= r.max.y
        };

        if self.state.stage_mode == SurfaceStageMode::Gallery {
            match &event.kind {
                UiEventKind::Frame { .. } => {
                    self.motion_theme = ctx.motion_theme();
                }
                UiEventKind::Pointer(p) => match p.kind {
                    PointerEventKind::Move | PointerEventKind::Enter => {
                        let hit = self
                            .gallery_rects
                            .iter()
                            .position(|r| contains(*r, p.position));
                        if hit != self.hovered_gallery_idx {
                            self.hovered_gallery_idx = hit;
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Leave | PointerEventKind::Cancel => {
                        if self.hovered_gallery_idx.take().is_some() {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Down if p.button == PointerButton::Primary => {
                        if let Some(idx) = self
                            .gallery_rects
                            .iter()
                            .position(|r| contains(*r, p.position))
                        {
                            self.pending_gallery_preset = Some(self.gallery_specs[idx].preset_key);
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
            return;
        }

        let surface_id = self.surface.id();
        let make_ptr_event = |p: &PointerEvent, kind: PointerEventKind| UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind,
                button: p.button,
                position: p.position,
                pressed: p.pressed,
                modifiers: p.modifiers,
            }),
            target: surface_id,
        };

        match &event.kind {
            UiEventKind::Frame { .. } => {
                self.motion_theme = ctx.motion_theme();
            }
            UiEventKind::Pointer(p) => {
                let in_surface = contains(self.surface.bounds(), p.position);
                match p.kind {
                    PointerEventKind::Enter => {
                        if in_surface && !self.surface_hovered {
                            self.surface_hovered = true;
                            let enter_ev = make_ptr_event(p, PointerEventKind::Enter);
                            self.surface.handle_event(ctx, &enter_ev);
                        }
                    }
                    PointerEventKind::Move => {
                        if self.dragging {
                            self.drag_offset =
                                self.drag_start_offset + (p.position - self.drag_start_pointer);
                            self.layout_stage_items();
                            self.dirty = true;
                            ctx.request_paint();
                            let move_ev = make_ptr_event(p, PointerEventKind::Move);
                            self.surface.handle_event(ctx, &move_ev);
                        } else if in_surface {
                            if !self.surface_hovered {
                                self.surface_hovered = true;
                                let enter_ev = make_ptr_event(p, PointerEventKind::Enter);
                                self.surface.handle_event(ctx, &enter_ev);
                            }
                            let move_ev = make_ptr_event(p, PointerEventKind::Move);
                            self.surface.handle_event(ctx, &move_ev);
                        } else if self.surface_hovered {
                            self.surface_hovered = false;
                            let leave_ev = make_ptr_event(p, PointerEventKind::Leave);
                            self.surface.handle_event(ctx, &leave_ev);
                        }
                    }
                    PointerEventKind::Leave => {
                        if self.surface_hovered {
                            self.surface_hovered = false;
                            let leave_ev = make_ptr_event(p, PointerEventKind::Leave);
                            self.surface.handle_event(ctx, &leave_ev);
                        }
                    }
                    PointerEventKind::Down if p.button == PointerButton::Primary => {
                        if in_surface {
                            self.dragging = true;
                            self.surface_pressed = true;
                            self.drag_start_pointer = p.position;
                            self.drag_start_offset = self.drag_offset;
                            if !self.surface_hovered {
                                self.surface_hovered = true;
                                let enter_ev = make_ptr_event(p, PointerEventKind::Enter);
                                self.surface.handle_event(ctx, &enter_ev);
                            }
                            let down_ev = make_ptr_event(p, PointerEventKind::Down);
                            self.surface.handle_event(ctx, &down_ev);
                        }
                    }
                    PointerEventKind::Down if p.button == PointerButton::Secondary => {
                        if contains(self.bounds, p.position) {
                            self.recenter();
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Up if p.button == PointerButton::Primary => {
                        if self.dragging || self.surface_pressed {
                            self.dragging = false;
                            self.surface_pressed = false;
                            let up_ev = make_ptr_event(p, PointerEventKind::Up);
                            self.surface.handle_event(ctx, &up_ev);
                            if !in_surface && self.surface_hovered {
                                self.surface_hovered = false;
                                let leave_ev = make_ptr_event(p, PointerEventKind::Leave);
                                self.surface.handle_event(ctx, &leave_ev);
                            }
                        }
                    }
                    PointerEventKind::Cancel => {
                        self.dragging = false;
                        if self.surface_pressed || self.surface_hovered {
                            self.surface_pressed = false;
                            self.surface_hovered = false;
                            let cancel_ev = make_ptr_event(p, PointerEventKind::Cancel);
                            self.surface.handle_event(ctx, &cancel_ev);
                        }
                    }
                    _ => {}
                }
            }
            _ => {
                self.surface.handle_event(ctx, event);
            }
        }
        if self.surface.invalidation().needs_paint() {
            self.dirty = true;
            ctx.request_paint();
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.push_clip(self.bounds);
        self.draw_background(renderer);
        match self.state.stage_mode {
            SurfaceStageMode::Hero => self.render_hero(renderer),
            SurfaceStageMode::Gallery => self.render_gallery(renderer),
        }
        self.draw_hud(renderer);
        renderer.pop_clip();
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }
}

impl WidgetSurface for StudioSurfaceStage {
    fn captures_pointer_before_children(&self, _position: Vec2) -> bool {
        true
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.surface);
        for s in &self.gallery_surfaces {
            visitor(s);
        }
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.surface);
        for s in &mut self.gallery_surfaces {
            visitor(s);
        }
    }
}
