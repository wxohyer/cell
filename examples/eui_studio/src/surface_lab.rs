//! EUI Studio「实验室 → Surface」实时实验室。
//!
//! 驱动新一代单 Pass 解析 SDF `eui::Surface` 控件：
//! - 5 种科学测试背景（深空曜石 / 温润浅纸 / 渐变网格舞台 / 柔和极光底色 / 透明棋盘格）；
//! - 实时指针跟手内反光 + `Rest / Hover / Active / Focus / Disabled` 状态切换与自动模式；
//! - 同步顶栏全局 `MotionTheme`（系统 / 利落 / 弹簧 / 减弱），实时显示弹簧 `SLEEPING / ACTIVE` 休眠态；
//! - 第三代三层 `erf()` 环境色阴影 vs 旧版硬黑阴影 A/B 对比；
//! - 同心圆角嵌套子卡片实时预览（`R_inner = max(R_outer - padding, 0)`）；
//! - 四角独立/联动圆角、Squircle 超椭圆、方向性渐变描边、1px 顶部发丝线、内外发光、防色带微噪点抖动全参数滑块与 Rust/JSON 导出。

use std::{any::Any, collections::BTreeMap, sync::Arc};

use eui::{
    EventContext, HitTestBehavior, LayoutConstraints, MotionPreset, MotionTheme, PointerButton,
    PointerEvent, PointerEventKind, Renderer, StrokeAlign, StrokeStyle, Surface, SurfaceCornerRadii, SurfaceInteractionState,
    SurfaceStyle, Theme, UiEvent, UiEventKind, UiValue, Widget, WidgetId, WidgetInvalidation,
    WidgetPolicy,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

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
    pub background: SurfaceLabBackground,
    pub style: SurfaceStyle,
    pub lock_radii: bool,
    pub padding: f32,
    pub concentric_preview: bool,
    pub forced_state: Option<SurfaceInteractionState>,
    pub shadow_enabled: bool,
    pub saved_shadow_strength: f32,
    pub ambient_tint_enabled: bool,
}

fn prototype_eui_dark_style() -> SurfaceStyle {
    let mut st = SurfaceStyle::default();
    st.radii = SurfaceCornerRadii::all(24.0);
    st.squircle = 0.45;
    st.fill_color = [0.102, 0.125, 0.169, 0.94]; // #1a202b
    st.fill_grad_strength = 0.55;
    st.glass_frost = 0.12;
    st.stroke.width = 1.5;
    st.stroke.align = StrokeAlign::Inside;
    st.stroke.color = [0.706, 0.796, 0.922, 0.38]; // #b4cbeb
    st.stroke.gradient_strength = 0.72;
    st.inner_glow.intensity = 0.58;
    st.inner_glow.spread_px = 22.0;
    st.inner_glow.light_angle_deg = 255.0;
    st.inner_glow.warmth = -0.20;
    st.inner_glow.hairline_strength = 0.90;
    st.outer_glow.color = [0.306, 0.553, 1.0]; // #4e8dff
    st.outer_glow.intensity = 0.24;
    st.outer_glow.radius_px = 30.0;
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

impl Default for SurfaceLabState {
    fn default() -> Self {
        let style = prototype_eui_dark_style();
        let mut s = Self {
            background: SurfaceLabBackground::Obsidian,
            saved_shadow_strength: style.shadow.strength,
            style,
            lock_radii: true,
            padding: 16.0,
            concentric_preview: true,
            forced_state: None,
            shadow_enabled: true,
            ambient_tint_enabled: true,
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

    pub fn apply_preset(&mut self, preset: &str) -> bool {
        match preset {
            "eui_dark" | "obsidian" => {
                self.background = SurfaceLabBackground::Obsidian;
                self.style = prototype_eui_dark_style();
                self.lock_radii = true;
                self.padding = 16.0;
                self.concentric_preview = true;
                self.forced_state = None;
                self.shadow_enabled = true;
                self.saved_shadow_strength = self.style.shadow.strength;
                self.ambient_tint_enabled = true;
                self.sync_ambient_color();
                true
            }
            "warm_paper" => {
                self.background = SurfaceLabBackground::WarmPaper;
                let mut st = SurfaceStyle::default();
                st.fill_color = [0.99, 0.985, 0.97, 0.96];
                st.radii = SurfaceCornerRadii::all(20.0);
                st.squircle = 0.65;
                st.stroke.color = [0.18, 0.15, 0.12, 0.18];
                st.stroke.width = 1.25;
                st.stroke.align = StrokeAlign::Inside;
                st.stroke.gradient_strength = 0.35;
                st.inner_glow.hairline_strength = 0.45;
                st.inner_glow.intensity = 0.22;
                st.inner_glow.spread_px = 22.0;
                st.inner_glow.warmth = 0.35;
                st.outer_glow.intensity = 0.0;
                st.shadow.legacy_hard_mode = false;
                st.shadow.strength = 0.62;
                st.shadow.blur_radius = 24.0;
                st.shadow.ambient_rgb = [0.24, 0.18, 0.12];
                st.shadow.is_light_theme = true;
                self.saved_shadow_strength = st.shadow.strength;
                self.shadow_enabled = true;
                self.style = st;
                self.lock_radii = true;
                self.padding = 16.0;
                self.ambient_tint_enabled = true;
                true
            }
            "node_selected" | "neon_focus" => {
                self.background = SurfaceLabBackground::SoftAurora;
                let mut st = SurfaceStyle::default();
                st.fill_color = [0.09, 0.11, 0.18, 0.92];
                st.radii = SurfaceCornerRadii::new(28.0, 28.0, 28.0, 28.0);
                st.squircle = 0.85;
                st.stroke.color = [0.42, 0.68, 1.0, 0.55];
                st.stroke.width = 1.8;
                st.stroke.align = StrokeAlign::Inside;
                st.stroke.gradient_strength = 0.78;
                st.inner_glow.hairline_strength = 0.72;
                st.inner_glow.intensity = 0.48;
                st.inner_glow.spread_px = 28.0;
                st.inner_glow.warmth = -0.35;
                st.outer_glow.color = [0.28, 0.58, 1.0];
                st.outer_glow.intensity = 0.48;
                st.outer_glow.radius_px = 30.0;
                st.focus_ring.color = [0.38, 0.74, 1.0];
                st.focus_ring.width_px = 2.5;
                st.focus_ring.gap_px = 4.0;
                self.saved_shadow_strength = st.shadow.strength;
                self.shadow_enabled = true;
                self.style = st;
                self.forced_state = Some(SurfaceInteractionState::Focus);
                self.ambient_tint_enabled = true;
                self.sync_ambient_color();
                true
            }
            "asym_badge" | "asymmetric" => {
                self.background = SurfaceLabBackground::GridStage;
                let mut st = SurfaceStyle::default();
                st.radii = SurfaceCornerRadii::new(40.0, 12.0, 40.0, 12.0);
                st.squircle = 0.75;
                st.stroke.width = 2.0;
                st.stroke.align = StrokeAlign::Center;
                st.stroke.gradient_strength = 0.65;
                st.outer_glow.intensity = 0.24;
                st.outer_glow.radius_px = 22.0;
                self.saved_shadow_strength = st.shadow.strength;
                self.shadow_enabled = true;
                self.style = st;
                self.lock_radii = false;
                self.padding = 14.0;
                self.concentric_preview = true;
                self.forced_state = None;
                self.ambient_tint_enabled = true;
                self.sync_ambient_color();
                true
            }
            "reset" => {
                *self = Self::default();
                true
            }
            _ => false,
        }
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
        self.style.to_rust_snippet()
    }

    pub fn to_json_string(&self) -> String {
        self.style.to_json_string()
    }

    pub fn push_to_view_model(&self, vm: &mut BTreeMap<String, UiValue>) {
        let r = self.style.radii;
        let inner = r.concentric_inset(self.padding);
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
            UiValue::Text(format!("{:.0}px", self.style.shadow.offset[0])),
        );
        vm.insert(
            "demo.surface.shadow_key_y".into(),
            UiValue::Number(self.style.shadow.offset[1] as f64),
        );
        vm.insert(
            "demo.surface.shadow_key_y_val".into(),
            UiValue::Text(format!("{:.0}px", self.style.shadow.offset[1])),
        );
        vm.insert(
            "demo.surface.shadow_tint_mix".into(),
            UiValue::Number((self.style.shadow.ambient_tint_mix * 100.0) as f64),
        );
        vm.insert(
            "demo.surface.shadow_tint_mix_val".into(),
            UiValue::Text(format!("{:.0}%", self.style.shadow.ambient_tint_mix * 100.0)),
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

        let read_bool = |key: &str, cur: bool| -> Option<bool> {
            match vm.get(key) {
                Some(UiValue::Bool(b)) if *b != cur => Some(*b),
                _ => None,
            }
        };
        let read_f32 = |key: &str, cur: f32| -> Option<f32> {
            match vm.get(key) {
                Some(UiValue::Number(v)) if (*v as f32 - cur).abs() > 1e-3 => Some(*v as f32),
                _ => None,
            }
        };

        if let Some(b) = read_bool("demo.surface.lock_radii", self.lock_radii) {
            self.lock_radii = b;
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

        // Radii with optional lock
        let prev_r = self.style.radii;
        let mut changed_r: Option<f32> = None;
        if let Some(v) = read_f32("demo.surface.r_tl", prev_r.tl) {
            self.style.radii.tl = v.clamp(0.0, 96.0);
            changed_r = Some(self.style.radii.tl);
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.r_tr", prev_r.tr) {
            self.style.radii.tr = v.clamp(0.0, 96.0);
            if changed_r.is_none() {
                changed_r = Some(self.style.radii.tr);
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.r_br", prev_r.br) {
            self.style.radii.br = v.clamp(0.0, 96.0);
            if changed_r.is_none() {
                changed_r = Some(self.style.radii.br);
            }
            dirty = true;
        }
        if let Some(v) = read_f32("demo.surface.r_bl", prev_r.bl) {
            self.style.radii.bl = v.clamp(0.0, 96.0);
            if changed_r.is_none() {
                changed_r = Some(self.style.radii.bl);
            }
            dirty = true;
        }
        if self.lock_radii
            && let Some(val) = changed_r
        {
            self.style.radii = SurfaceCornerRadii::all(val);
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

        if let Some(b) = read_bool("demo.surface.shadow_en", self.shadow_enabled) {
            self.shadow_enabled = b;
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
        if let Some(b) = read_bool(
            "demo.surface.shadow_ambient_tint",
            self.ambient_tint_enabled,
        ) {
            self.ambient_tint_enabled = b;
            self.sync_ambient_color();
            dirty = true;
        }
        if let Some(v) = read_f32(
            "demo.surface.shadow_key_op",
            self.style.shadow.strength * 100.0,
        ) {
            self.style.shadow.strength = (v / 100.0).clamp(0.0, 1.5);
            if self.style.shadow.strength > 0.01 {
                self.saved_shadow_strength = self.style.shadow.strength;
                self.shadow_enabled = true;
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
        if let Some(v) = read_f32(
            "demo.surface.shadow_tint_mix",
            self.style.shadow.ambient_tint_mix * 100.0,
        ) {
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

/// EUI Studio 中栏实时渲染舞台：承载真实 `eui::Surface` 控件与 5 种科学测试背景 + 实时弹簧 HUD。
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
            let cy = v - 0.5;
            for x in 0..width {
                let u = (x as f32 + 0.5) / wf;
                let cx = (u - 0.5) * aspect;
                let dist = (cx * cx + cy * cy).sqrt();

                let mut col = match bg {
                    // HTML 原型 evalBackground themeId == 0（深空曜石）
                    SurfaceLabBackground::Obsidian => {
                        let t = 1.0 - Self::smoothstep(0.0, 0.92, dist);
                        Self::mix3([0.043, 0.050, 0.068], [0.078, 0.095, 0.132], t)
                    }
                    // HTML 原型 evalBackground themeId == 1（温润浅纸）
                    SurfaceLabBackground::WarmPaper => {
                        let t = Self::smoothstep(0.15, 0.95, dist);
                        Self::mix3([0.965, 0.952, 0.928], [0.905, 0.888, 0.858], t)
                    }
                    // HTML 原型 evalBackground themeId == 2（渐变网格舞台）
                    SurfaceLabBackground::GridStage => {
                        let mut c = Self::mix3([0.065, 0.088, 0.145], [0.105, 0.075, 0.145], v);
                        let dx = cx - (-0.18);
                        let dy = cy - (-0.14);
                        let spot = (-(dx * dx + dy * dy) * 3.8).exp();
                        c[0] += 0.09 * spot;
                        c[1] += 0.15 * spot;
                        c[2] += 0.28 * spot;
                        c
                    }
                    // HTML 原型 evalBackground themeId == 3（柔和极光底色：三光团高斯漫反射）
                    SurfaceLabBackground::SoftAurora => {
                        let mut c = [0.055, 0.072, 0.118];
                        let (ax, ay) = (-0.28_f32, -0.18_f32);
                        let (bx, by) = (0.30_f32, 0.16_f32);
                        let (gx, gy) = (0.04_f32, -0.26_f32);
                        let e_a = (-((cx - ax).powi(2) + (cy - ay).powi(2)) * 3.1).exp() * 0.65;
                        let e_b = (-((cx - bx).powi(2) + (cy - by).powi(2)) * 2.9).exp() * 0.62;
                        let e_c = (-((cx - gx).powi(2) + (cy - gy).powi(2)) * 4.2).exp() * 0.42;
                        c[0] += 0.10 * e_a + 0.38 * e_b + 0.12 * e_c;
                        c[1] += 0.42 * e_a + 0.18 * e_b + 0.56 * e_c;
                        c[2] += 0.62 * e_a + 0.64 * e_b + 0.46 * e_c;
                        c
                    }
                    SurfaceLabBackground::TransparentCheckerboard => [0.9, 0.9, 0.9],
                };

                // 微量 Interleaved Gradient Noise 防 8-bit 暗部色带
                let grain = Self::ign(x as f32, y as f32) * 0.004;
                col[0] = (col[0] + grain).clamp(0.0, 1.0);
                col[1] = (col[1] + grain).clamp(0.0, 1.0);
                col[2] = (col[2] + grain).clamp(0.0, 1.0);

                let idx = ((y * width + x) * 4) as usize;
                data[idx] = (col[0] * 255.0 + 0.5) as u8;
                data[idx + 1] = (col[1] * 255.0 + 0.5) as u8;
                data[idx + 2] = (col[2] * 255.0 + 0.5) as u8;
                data[idx + 3] = 255;
            }
        }
        Arc::from(data)
    }
}

pub struct StudioSurfaceStage {
    id: WidgetId,
    state: SurfaceLabState,
    surface: Surface,
    motion_theme: MotionTheme,
    bg_textures: StageBgTextures,
    bounds: Rect,
    drag_offset: Vec2,
    dragging: bool,
    drag_start_pointer: Vec2,
    drag_start_offset: Vec2,
    surface_hovered: bool,
    surface_pressed: bool,
    dirty: bool,
}

impl StudioSurfaceStage {
    pub fn new() -> Self {
        let state = SurfaceLabState::default();
        let mut surface = Surface::new()
            .with_style(state.style)
            .with_preferred_size(Vec2::new(360.0, 230.0))
            .with_padding(state.padding);
        surface.set_concentric_preview(state.concentric_preview);
        Self {
            id: Uuid::new_v4(),
            state,
            surface,
            motion_theme: MotionTheme::default(),
            bg_textures: StageBgTextures::build(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            drag_offset: Vec2::ZERO,
            dragging: false,
            drag_start_pointer: Vec2::ZERO,
            drag_start_offset: Vec2::ZERO,
            surface_hovered: false,
            surface_pressed: false,
            dirty: true,
        }
    }

    pub fn set_state(&mut self, state: SurfaceLabState) {
        self.state = state;
        self.surface.set_style(self.state.style);
        self.surface.set_padding(self.state.padding);
        self.surface
            .set_concentric_preview(self.state.concentric_preview);
        self.surface.set_forced_state(self.state.forced_state);
        self.dirty = true;
    }

    pub fn recenter(&mut self) {
        self.drag_offset = Vec2::ZERO;
        self.dragging = false;
        self.layout_centered_surface();
        self.dirty = true;
    }

    pub fn surface(&self) -> &Surface {
        &self.surface
    }

    fn layout_centered_surface(&mut self) {
        let size = self.bounds.size();
        let card_w = (size.x * 0.50).clamp(260.0, 420.0);
        let card_h = (size.y * 0.42).clamp(170.0, 268.0);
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
                renderer.draw_raster(&self.bg_textures.grid_stage, w, h, r, Color32::from_rgb(255, 255, 255));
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
                renderer.draw_raster(&self.bg_textures.soft_aurora, w, h, r, Color32::from_rgb(255, 255, 255));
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

    fn draw_hud(&self, renderer: &mut Renderer) {
        let is_light = self.state.background.is_light();
        let (pill_bg, pill_border, text_col, sleep_col, active_col) = if is_light {
            (
                Color32::from_rgba_unmultiplied(255, 255, 255, 216),
                Color32::from_rgba_unmultiplied(15, 23, 42, 28),
                Color32::from_rgba_unmultiplied(30, 41, 59, 230),
                Color32::from_rgb(5, 150, 105),
                Color32::from_rgb(217, 119, 6),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(15, 23, 42, 188),
                Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                Color32::from_rgba_unmultiplied(226, 232, 240, 232),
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
        let shadow_name = if !self.state.shadow_enabled || self.state.style.shadow.strength <= 0.001
        {
            "阴影关闭"
        } else if self.state.style.shadow.legacy_hard_mode {
            "旧版死黑硬影"
        } else {
            "第 3 代 erf() 环境色阴影"
        };

        let avail_w = (self.bounds.width() - 28.0).max(220.0);
        let top_w = avail_w.min(540.0);
        let top_hud = Rect::from_min_max(
            self.bounds.min + Vec2::new(14.0, 12.0),
            self.bounds.min + Vec2::new(14.0 + top_w, 40.0),
        );
        renderer.draw_rounded_rect(
            top_hud,
            CornerRadii::uniform(8.0),
            Some(pill_bg),
            Some(StrokeStyle::new(pill_border, 1.0)),
        );
        let top_text = format!(
            "{}  ·  状态: {}  ·  动效: {}  ·  {}",
            self.state.background.label_zh(),
            state_name,
            motion_name,
            shadow_name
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
        let inner = self.surface.concentric_inner_radii();
        let bot_w = avail_w.min(620.0);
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
            CornerRadii::uniform(8.0),
            Some(pill_bg),
            Some(StrokeStyle::new(pill_border, 1.0)),
        );
        let bottom_text = format!(
            "Spring: {}  ·  scale {:.3} · lift {:.1}px  ·  R_in [{:.0},{:.0},{:.0},{:.0}]  ·  拖动卡片 / 右键复位",
            sleep_label, m.scale.value, m.lift_px.value, inner.tl, inner.tr, inner.br, inner.bl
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
        Vec2::new(520.0, 420.0)
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(Vec2::new(
            constraints.max.x.min(1200.0).max(360.0),
            constraints.max.y.min(900.0).max(340.0),
        ))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        self.layout_centered_surface();
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty || self.surface.invalidation().needs_paint() {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.surface.mark_clean();
    }

    fn widget_policy(&self) -> WidgetPolicy {
        let mut policy = WidgetPolicy::DEFAULT;
        policy.hit_test_behavior = HitTestBehavior::SelfAndChildren;
        policy.needs_frame = self.surface.widget_policy().needs_frame;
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
                self.surface.handle_event(ctx, event);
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
                            self.layout_centered_surface();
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
        self.surface.render(renderer);

        let sb = self.surface.bounds();
        let lum =
            self.state.style.fill_color[0] + self.state.style.fill_color[1] + self.state.style.fill_color[2];
        let text_col = if lum > 1.8 {
            Color32::from_rgba_unmultiplied(15, 23, 42, 220)
        } else {
            Color32::from_rgba_unmultiplied(241, 245, 249, 230)
        };
        let sub_col = if lum > 1.8 {
            Color32::from_rgba_unmultiplied(71, 85, 105, 200)
        } else {
            Color32::from_rgba_unmultiplied(148, 163, 184, 210)
        };
        let pad = self.state.padding.max(14.0);
        renderer.draw_text(
            sb.min + Vec2::new(pad + 10.0, pad + 12.0),
            "EUI Surface",
            text_col,
            16.0,
            None,
        );
        renderer.draw_text(
            sb.min + Vec2::new(pad + 10.0, pad + 36.0),
            "Single-Pass Analytic SDF · 0 Blur RT",
            sub_col,
            12.0,
            None,
        );
        self.draw_hud(renderer);
        renderer.pop_clip();
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
