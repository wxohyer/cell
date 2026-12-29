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
mod presets;
mod stage;
mod state_actions;

use presets::*;
pub use stage::StudioSurfaceStage;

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
