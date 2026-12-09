//! Blender F-Curve 风格时间轴定义：支持多轨道（Float / Vector / Color / Event）、
//! 完整贝塞尔控制柄（Free / Aligned / Vector / Auto / AutoClamped）、13 种插值模式与 4 种缓动类型。
use crate::{DefinitionError, PinDirection, PinType, SignatureShape};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::f64::consts::{FRAC_PI_2, PI};
use std::fmt::Write;

/// 默认时间轴（v2 紧凑文本格式）：5 秒时长，含一条默认浮点轨 `NewTrack_0`。
pub const DEFAULT_TIMELINE: &str = "v2;5;0,0,0,0|F:track_0:NewTrack_0:0,0,L;5,1,L";

pub const MAX_TIMELINE_KEYS: usize = 64;
pub const MAX_TIMELINE_TRACKS: usize = 16;
pub const DEFAULT_BACK_OVERSHOOT: f64 = 1.70158;
const MAX_TEXT_BYTES: usize = 131_072;
const MAX_DURATION: f64 = 1_000_000.0;
const MAX_ABS_VALUE: f64 = 1_000_000_000_000.0;
const MAX_TRACK_ID_BYTES: usize = 64;
const MAX_TRACK_NAME_BYTES: usize = 128;

/// 保留的固定引脚 ID，轨道 ID 不得与之冲突。
const RESERVED_TIMELINE_PIN_IDS: &[&str] = &[
    "play",
    "play_from_start",
    "stop",
    "reverse",
    "reverse_from_end",
    "set_new_time",
    "new_time",
    "update",
    "finished",
    "direction",
    "exec",
    "then",
    "completed",
];

/// Blender 风格贝塞尔控制柄类型（与 Graph Editor Handle Type 一一对应）。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineHandleType {
    /// 左右手柄完全独立。
    Free,
    /// 左右手柄保持共线，长度可独立调整。
    Aligned,
    /// 手柄自动指向相邻关键帧，形成折线/直线段。
    Vector,
    /// 自动计算平滑切线。
    Auto,
    /// 自动计算平滑切线并钳制极值，防止曲线过冲（Blender 默认）。
    #[default]
    AutoClamped,
}

impl TimelineHandleType {
    pub const ALL: [Self; 5] = [
        Self::Free,
        Self::Aligned,
        Self::Vector,
        Self::Auto,
        Self::AutoClamped,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Free => "自由",
            Self::Aligned => "对齐",
            Self::Vector => "矢量",
            Self::Auto => "自动",
            Self::AutoClamped => "自动钳制",
        }
    }

    pub const fn english_label(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Aligned => "Aligned",
            Self::Vector => "Vector",
            Self::Auto => "Automatic",
            Self::AutoClamped => "Auto Clamped",
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::Free => "F",
            Self::Aligned => "A",
            Self::Vector => "V",
            Self::Auto => "U",
            Self::AutoClamped => "C",
        }
    }

    pub fn from_code(code: &str) -> Result<Self, String> {
        match code.trim() {
            "F" => Ok(Self::Free),
            "A" => Ok(Self::Aligned),
            "V" => Ok(Self::Vector),
            "U" => Ok(Self::Auto),
            "C" => Ok(Self::AutoClamped),
            _ => Err(format!("未知的控制柄类型：{code}")),
        }
    }
}

/// Blender 风格关键帧插值模式（完整覆盖 Interpolation / Easing / Dynamic Effects 三组共 13 种）。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineInterpMode {
    Constant,
    #[default]
    Linear,
    Bezier,
    Sine,
    Quad,
    Cubic,
    Quart,
    Quint,
    Expo,
    Circ,
    Back,
    Bounce,
    Elastic,
}

impl TimelineInterpMode {
    pub const INTERPOLATION_GROUP: [Self; 3] = [Self::Constant, Self::Linear, Self::Bezier];
    pub const EASING_GROUP: [Self; 7] = [
        Self::Sine,
        Self::Quad,
        Self::Cubic,
        Self::Quart,
        Self::Quint,
        Self::Expo,
        Self::Circ,
    ];
    pub const DYNAMIC_GROUP: [Self; 3] = [Self::Back, Self::Bounce, Self::Elastic];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Constant => "常量",
            Self::Linear => "线性",
            Self::Bezier => "贝塞尔",
            Self::Sine => "正弦",
            Self::Quad => "二次",
            Self::Cubic => "三次",
            Self::Quart => "四次",
            Self::Quint => "五次",
            Self::Expo => "指数",
            Self::Circ => "圆形",
            Self::Back => "回弹",
            Self::Bounce => "弹跳",
            Self::Elastic => "弹性",
        }
    }

    pub const fn english_label(self) -> &'static str {
        match self {
            Self::Constant => "Constant",
            Self::Linear => "Linear",
            Self::Bezier => "Bézier",
            Self::Sine => "Sinusoidal",
            Self::Quad => "Quadratic",
            Self::Cubic => "Cubic",
            Self::Quart => "Quartic",
            Self::Quint => "Quintic",
            Self::Expo => "Exponential",
            Self::Circ => "Circular",
            Self::Back => "Back",
            Self::Bounce => "Bounce",
            Self::Elastic => "Elastic",
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::Constant => "S",
            Self::Linear => "L",
            Self::Bezier => "B",
            Self::Sine => "SI",
            Self::Quad => "Q2",
            Self::Cubic => "Q3",
            Self::Quart => "Q4",
            Self::Quint => "Q5",
            Self::Expo => "EX",
            Self::Circ => "CI",
            Self::Back => "BK",
            Self::Bounce => "BO",
            Self::Elastic => "EL",
        }
    }

    pub fn from_code(code: &str) -> Result<Self, String> {
        match code.trim() {
            "" | "L" => Ok(Self::Linear),
            "S" => Ok(Self::Constant),
            "B" | "C" => Ok(Self::Bezier),
            "SI" => Ok(Self::Sine),
            "Q2" => Ok(Self::Quad),
            "Q3" => Ok(Self::Cubic),
            "Q4" => Ok(Self::Quart),
            "Q5" => Ok(Self::Quint),
            "EX" => Ok(Self::Expo),
            "CI" => Ok(Self::Circ),
            "BK" => Ok(Self::Back),
            "BO" => Ok(Self::Bounce),
            "EL" => Ok(Self::Elastic),
            _ => Err(format!("未知的关键帧插值模式：{code}")),
        }
    }

    pub const fn is_bezier(self) -> bool {
        matches!(self, Self::Bezier)
    }

    pub const fn supports_easing(self) -> bool {
        matches!(
            self,
            Self::Sine
                | Self::Quad
                | Self::Cubic
                | Self::Quart
                | Self::Quint
                | Self::Expo
                | Self::Circ
                | Self::Back
                | Self::Bounce
                | Self::Elastic
        )
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Linear => Self::Bezier,
            Self::Bezier => Self::Constant,
            Self::Constant => Self::Linear,
            _ => Self::Bezier,
        }
    }
}

/// Blender 风格缓动方向类型（与 Graph Editor Easing Type 一一对应）。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineEasingType {
    /// 自动缓动（动态效果默认 EaseOut，多项式/三角默认 EaseIn）。
    #[default]
    Auto,
    EaseIn,
    EaseOut,
    EaseInOut,
}

impl TimelineEasingType {
    pub const ALL: [Self; 4] = [Self::Auto, Self::EaseIn, Self::EaseOut, Self::EaseInOut];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动缓动",
            Self::EaseIn => "缓入",
            Self::EaseOut => "缓出",
            Self::EaseInOut => "缓入缓出",
        }
    }

    pub const fn english_label(self) -> &'static str {
        match self {
            Self::Auto => "Automatic Easing",
            Self::EaseIn => "Ease In",
            Self::EaseOut => "Ease Out",
            Self::EaseInOut => "Ease In and Out",
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::Auto => "A",
            Self::EaseIn => "I",
            Self::EaseOut => "O",
            Self::EaseInOut => "IO",
        }
    }

    pub fn from_code(code: &str) -> Result<Self, String> {
        match code.trim() {
            "" | "A" => Ok(Self::Auto),
            "I" => Ok(Self::EaseIn),
            "O" => Ok(Self::EaseOut),
            "IO" => Ok(Self::EaseInOut),
            _ => Err(format!("未知的缓动类型：{code}")),
        }
    }
}

fn default_handle() -> [f64; 2] {
    [0.0, 0.0]
}

fn default_back_overshoot() -> f64 {
    DEFAULT_BACK_OVERSHOOT
}

/// 标量曲线关键帧（对标 Blender `BezTriple`，用于 Float / Vector 分量 / Color 分量）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineFloatKey {
    pub time: f64,
    pub value: f64,
    #[serde(default)]
    pub interp: TimelineInterpMode,
    #[serde(default)]
    pub easing: TimelineEasingType,
    #[serde(default = "default_handle")]
    pub handle_left: [f64; 2],
    #[serde(default)]
    pub handle_left_type: TimelineHandleType,
    #[serde(default = "default_handle")]
    pub handle_right: [f64; 2],
    #[serde(default)]
    pub handle_right_type: TimelineHandleType,
    #[serde(default = "default_back_overshoot")]
    pub back: f64,
    #[serde(default)]
    pub amplitude: f64,
    #[serde(default)]
    pub period: f64,
}

impl TimelineFloatKey {
    pub const fn linear(time: f64, value: f64) -> Self {
        Self {
            time,
            value,
            interp: TimelineInterpMode::Linear,
            easing: TimelineEasingType::Auto,
            handle_left: [time - 0.25, value],
            handle_left_type: TimelineHandleType::AutoClamped,
            handle_right: [time + 0.25, value],
            handle_right_type: TimelineHandleType::AutoClamped,
            back: DEFAULT_BACK_OVERSHOOT,
            amplitude: 0.0,
            period: 0.0,
        }
    }

    pub const fn bezier(time: f64, value: f64) -> Self {
        Self {
            time,
            value,
            interp: TimelineInterpMode::Bezier,
            easing: TimelineEasingType::Auto,
            handle_left: [time - 0.25, value],
            handle_left_type: TimelineHandleType::AutoClamped,
            handle_right: [time + 0.25, value],
            handle_right_type: TimelineHandleType::AutoClamped,
            back: DEFAULT_BACK_OVERSHOOT,
            amplitude: 0.0,
            period: 0.0,
        }
    }

    pub const fn with_interp(time: f64, value: f64, interp: TimelineInterpMode) -> Self {
        Self {
            time,
            value,
            interp,
            easing: TimelineEasingType::Auto,
            handle_left: [time - 0.25, value],
            handle_left_type: TimelineHandleType::AutoClamped,
            handle_right: [time + 0.25, value],
            handle_right_type: TimelineHandleType::AutoClamped,
            back: DEFAULT_BACK_OVERSHOOT,
            amplitude: 0.0,
            period: 0.0,
        }
    }

    pub fn set_handle_type(&mut self, handle_type: TimelineHandleType) {
        self.handle_left_type = handle_type;
        self.handle_right_type = handle_type;
    }

    /// 移动关键帧坐标，同时平移左右控制柄保持相对偏移不变。
    pub fn translate_to(&mut self, new_time: f64, new_value: f64) {
        let dt = new_time - self.time;
        let dv = new_value - self.value;
        self.time = new_time;
        self.value = new_value;
        self.handle_left[0] += dt;
        self.handle_left[1] += dv;
        self.handle_right[0] += dt;
        self.handle_right[1] += dv;
    }

    /// 拖动单侧控制柄（遵循 Blender 规则：Auto/AutoClamped 自动转为 Aligned，Vector 转为 Free，Aligned 保持共线）。
    pub fn drag_handle(&mut self, is_right: bool, target_time: f64, target_value: f64) {
        let cur_type = if is_right {
            self.handle_right_type
        } else {
            self.handle_left_type
        };
        let next_type = match cur_type {
            TimelineHandleType::Auto | TimelineHandleType::AutoClamped => {
                TimelineHandleType::Aligned
            }
            TimelineHandleType::Vector => TimelineHandleType::Free,
            other => other,
        };
        if next_type == TimelineHandleType::Aligned {
            self.handle_left_type = TimelineHandleType::Aligned;
            self.handle_right_type = TimelineHandleType::Aligned;
        } else if is_right {
            self.handle_right_type = next_type;
        } else {
            self.handle_left_type = next_type;
        }

        // 限制手柄不跨越关键帧自身时间点（避免曲线时间回折）
        let clamped_t = if is_right {
            target_time.max(self.time)
        } else {
            target_time.min(self.time)
        };
        if is_right {
            self.handle_right = [clamped_t, target_value];
        } else {
            self.handle_left = [clamped_t, target_value];
        }

        // 对齐手柄：反向保持共线，且维持对侧手柄原有长度
        if self.handle_left_type == TimelineHandleType::Aligned
            && self.handle_right_type == TimelineHandleType::Aligned
        {
            let active = if is_right {
                self.handle_right
            } else {
                self.handle_left
            };
            let other = if is_right {
                self.handle_left
            } else {
                self.handle_right
            };
            let dx = active[0] - self.time;
            let dy = active[1] - self.value;
            let len = (dx * dx + dy * dy).sqrt();
            if len > 1e-6 {
                let odx = other[0] - self.time;
                let ody = other[1] - self.value;
                let olen = (odx * odx + ody * ody).sqrt().max(len);
                let nx = -dx / len;
                let ny = -dy / len;
                let aligned = [self.time + nx * olen, self.value + ny * olen];
                if is_right {
                    self.handle_left = [aligned[0].min(self.time), aligned[1]];
                } else {
                    self.handle_right = [aligned[0].max(self.time), aligned[1]];
                }
            }
        }
    }

    fn has_default_dynamic_params(&self) -> bool {
        (self.back - DEFAULT_BACK_OVERSHOOT).abs() < 1e-6
            && self.amplitude == 0.0
            && self.period == 0.0
    }

    fn can_encode_compact(&self) -> bool {
        matches!(
            self.interp,
            TimelineInterpMode::Linear | TimelineInterpMode::Constant
        ) && self.easing == TimelineEasingType::Auto
            && self.handle_left_type == TimelineHandleType::AutoClamped
            && self.handle_right_type == TimelineHandleType::AutoClamped
            && self.has_default_dynamic_params()
    }
}

/// 按 Blender `calchandles_fcurve` 规则重算曲线上所有 Auto / AutoClamped / Vector / Aligned 控制柄。
pub fn recalculate_handles(keys: &mut [TimelineFloatKey]) {
    let n = keys.len();
    if n == 0 {
        return;
    }
    let coords: Vec<[f64; 2]> = keys.iter().map(|k| [k.time, k.value]).collect();
    for (i, key) in keys.iter_mut().enumerate() {
        let p = coords[i];
        let prev = if i > 0 { Some(coords[i - 1]) } else { None };
        let next = if i + 1 < n { Some(coords[i + 1]) } else { None };

        // 1. Auto / AutoClamped 自动切线计算
        let left_auto = matches!(
            key.handle_left_type,
            TimelineHandleType::Auto | TimelineHandleType::AutoClamped
        );
        let right_auto = matches!(
            key.handle_right_type,
            TimelineHandleType::Auto | TimelineHandleType::AutoClamped
        );
        if left_auto || right_auto {
            let clamped = key.handle_left_type == TimelineHandleType::AutoClamped
                || key.handle_right_type == TimelineHandleType::AutoClamped;
            let (hl, hr) = compute_auto_handles(p, prev, next, clamped);
            if left_auto {
                key.handle_left = hl;
            }
            if right_auto {
                key.handle_right = hr;
            }
        }

        // 2. Vector 手柄：指向相邻关键帧 1/3 处
        if key.handle_left_type == TimelineHandleType::Vector {
            key.handle_left = if let Some(pr) = prev {
                [p[0] - (p[0] - pr[0]) / 3.0, p[1] - (p[1] - pr[1]) / 3.0]
            } else if let Some(nx) = next {
                [p[0] - (nx[0] - p[0]) / 3.0, p[1] - (nx[1] - p[1]) / 3.0]
            } else {
                [p[0] - 0.25, p[1]]
            };
        }
        if key.handle_right_type == TimelineHandleType::Vector {
            key.handle_right = if let Some(nx) = next {
                [p[0] + (nx[0] - p[0]) / 3.0, p[1] + (nx[1] - p[1]) / 3.0]
            } else if let Some(pr) = prev {
                [p[0] + (p[0] - pr[0]) / 3.0, p[1] + (p[1] - pr[1]) / 3.0]
            } else {
                [p[0] + 0.25, p[1]]
            };
        }

        // 3. Aligned 手柄：若刚从其他类型切换而来且不共线，按均值切线对齐
        if key.handle_left_type == TimelineHandleType::Aligned
            && key.handle_right_type == TimelineHandleType::Aligned
        {
            let ldx = key.handle_left[0] - p[0];
            let ldy = key.handle_left[1] - p[1];
            let rdx = key.handle_right[0] - p[0];
            let rdy = key.handle_right[1] - p[1];
            let llen = (ldx * ldx + ldy * ldy).sqrt();
            let rlen = (rdx * rdx + rdy * rdy).sqrt();
            if llen > 1e-6 && rlen > 1e-6 {
                let cross = (ldx * rdy - ldy * rdx).abs() / (llen * rlen);
                if cross > 1e-3 {
                    let tx = rdx / rlen - ldx / llen;
                    let ty = rdy / rlen - ldy / llen;
                    let tlen = (tx * tx + ty * ty).sqrt();
                    if tlen > 1e-6 {
                        let nx = (tx / tlen).max(0.0);
                        let ny = ty / tlen;
                        key.handle_right = [p[0] + nx * rlen, p[1] + ny * rlen];
                        key.handle_left = [p[0] - nx * llen, p[1] - ny * llen];
                    }
                }
            }
        }
    }
}

fn compute_auto_handles(
    p: [f64; 2],
    prev: Option<[f64; 2]>,
    next: Option<[f64; 2]>,
    clamped: bool,
) -> ([f64; 2], [f64; 2]) {
    match (prev, next) {
        (Some(pr), Some(nx)) => {
            let dx_l = (p[0] - pr[0]).max(1e-6);
            let dy_l = p[1] - pr[1];
            let dx_r = (nx[0] - p[0]).max(1e-6);
            let dy_r = nx[1] - p[1];

            let len_l = (dx_l * dx_l + dy_l * dy_l).sqrt().max(1e-6);
            let len_r = (dx_r * dx_r + dy_r * dy_r).sqrt().max(1e-6);
            let tx = dx_l / len_l + dx_r / len_r;
            let ty = dy_l / len_l + dy_r / len_r;
            let mut slope = if tx.abs() > 1e-6 { ty / tx } else { 0.0 };

            let hl_dx = dx_l / 3.0;
            let hr_dx = dx_r / 3.0;

            if clamped {
                // 极值点或平台处切线置平，防止过冲
                if dy_l * dy_r <= 0.0 {
                    slope = 0.0;
                } else {
                    let max_slope_l = (dy_l / hl_dx).abs();
                    let max_slope_r = (dy_r / hr_dx).abs();
                    let max_slope = max_slope_l.min(max_slope_r);
                    slope = slope.clamp(-max_slope, max_slope);
                }
            }

            (
                [p[0] - hl_dx, p[1] - slope * hl_dx],
                [p[0] + hr_dx, p[1] + slope * hr_dx],
            )
        }
        (None, Some(nx)) => {
            let dx = ((nx[0] - p[0]) / 3.0).max(1e-4);
            let slope = if clamped {
                0.0
            } else {
                (nx[1] - p[1]) / (nx[0] - p[0]).max(1e-6)
            };
            ([p[0] - dx, p[1] - slope * dx], [p[0] + dx, p[1] + slope * dx])
        }
        (Some(pr), None) => {
            let dx = ((p[0] - pr[0]) / 3.0).max(1e-4);
            let slope = if clamped {
                0.0
            } else {
                (p[1] - pr[1]) / (p[0] - pr[0]).max(1e-6)
            };
            ([p[0] - dx, p[1] - slope * dx], [p[0] + dx, p[1] + slope * dx])
        }
        (None, None) => ([p[0] - 0.25, p[1]], [p[0] + 0.25, p[1]]),
    }
}

/// 事件轨道关键帧：播放头经过该时间点时触发对应事件执行引脚。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineEventKey {
    pub time: f64,
}

/// 时间轴轨道类型与关键帧数据。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TimelineTrackKind {
    Float {
        #[serde(default)]
        keys: Vec<TimelineFloatKey>,
    },
    Vector {
        #[serde(default)]
        x: Vec<TimelineFloatKey>,
        #[serde(default)]
        y: Vec<TimelineFloatKey>,
        #[serde(default)]
        z: Vec<TimelineFloatKey>,
    },
    Color {
        #[serde(default)]
        r: Vec<TimelineFloatKey>,
        #[serde(default)]
        g: Vec<TimelineFloatKey>,
        #[serde(default)]
        b: Vec<TimelineFloatKey>,
        #[serde(default)]
        a: Vec<TimelineFloatKey>,
    },
    Event {
        #[serde(default)]
        keys: Vec<TimelineEventKey>,
    },
}

impl TimelineTrackKind {
    pub const fn pin_type(&self) -> PinType {
        match self {
            Self::Float { .. } => PinType::Number,
            Self::Vector { .. } => PinType::Vector,
            Self::Color { .. } => PinType::Color,
            Self::Event { .. } => PinType::Flow,
        }
    }

    pub const fn type_label(&self) -> &'static str {
        match self {
            Self::Float { .. } => "浮点",
            Self::Vector { .. } => "向量",
            Self::Color { .. } => "颜色",
            Self::Event { .. } => "事件",
        }
    }

    pub fn max_key_time(&self) -> Option<f64> {
        let mut best: Option<f64> = None;
        let mut consider = |t: f64| {
            best = Some(best.map_or(t, |cur| cur.max(t)));
        };
        match self {
            Self::Float { keys } => {
                if let Some(last) = keys.last() {
                    consider(last.time);
                }
            }
            Self::Vector { x, y, z } => {
                for curve in [x, y, z] {
                    if let Some(last) = curve.last() {
                        consider(last.time);
                    }
                }
            }
            Self::Color { r, g, b, a } => {
                for curve in [r, g, b, a] {
                    if let Some(last) = curve.last() {
                        consider(last.time);
                    }
                }
            }
            Self::Event { keys } => {
                if let Some(last) = keys.last() {
                    consider(last.time);
                }
            }
        }
        best
    }
}

/// 单条时间轴轨道定义。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineTrack {
    /// 稳定引脚 ID（重命名轨道时不破坏已有连线）。
    pub id: String,
    /// 显示名称（也是输出引脚标签）。
    pub name: String,
    #[serde(flatten)]
    pub kind: TimelineTrackKind,
}

impl TimelineTrack {
    pub fn new_float(id: impl Into<String>, name: impl Into<String>, length: f64) -> Self {
        let mut keys = vec![
            TimelineFloatKey::bezier(0.0, 0.0),
            TimelineFloatKey::bezier(length, 1.0),
        ];
        recalculate_handles(&mut keys);
        Self {
            id: id.into(),
            name: name.into(),
            kind: TimelineTrackKind::Float { keys },
        }
    }

    pub fn new_vector(id: impl Into<String>, name: impl Into<String>, length: f64) -> Self {
        let mut x = vec![
            TimelineFloatKey::bezier(0.0, 0.0),
            TimelineFloatKey::bezier(length, 1.0),
        ];
        let mut y = vec![TimelineFloatKey::bezier(0.0, 0.0)];
        let mut z = vec![TimelineFloatKey::bezier(0.0, 0.0)];
        recalculate_handles(&mut x);
        recalculate_handles(&mut y);
        recalculate_handles(&mut z);
        Self {
            id: id.into(),
            name: name.into(),
            kind: TimelineTrackKind::Vector { x, y, z },
        }
    }

    pub fn new_color(id: impl Into<String>, name: impl Into<String>, length: f64) -> Self {
        let mut r = vec![
            TimelineFloatKey::bezier(0.0, 1.0),
            TimelineFloatKey::bezier(length, 0.2),
        ];
        let mut g = vec![
            TimelineFloatKey::bezier(0.0, 1.0),
            TimelineFloatKey::bezier(length, 0.6),
        ];
        let mut b = vec![
            TimelineFloatKey::bezier(0.0, 1.0),
            TimelineFloatKey::bezier(length, 1.0),
        ];
        let mut a = vec![TimelineFloatKey::bezier(0.0, 1.0)];
        recalculate_handles(&mut r);
        recalculate_handles(&mut g);
        recalculate_handles(&mut b);
        recalculate_handles(&mut a);
        Self {
            id: id.into(),
            name: name.into(),
            kind: TimelineTrackKind::Color { r, g, b, a },
        }
    }

    pub fn new_event(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: TimelineTrackKind::Event { keys: Vec::new() },
        }
    }

    pub fn sample_float(&self, seconds: f64) -> Option<f64> {
        let TimelineTrackKind::Float { keys } = &self.kind else {
            return None;
        };
        Some(sample_float_keys(keys, seconds))
    }

    pub fn sample_vector(&self, seconds: f64) -> Option<[f64; 3]> {
        let TimelineTrackKind::Vector { x, y, z } = &self.kind else {
            return None;
        };
        Some([
            sample_float_keys(x, seconds),
            sample_float_keys(y, seconds),
            sample_float_keys(z, seconds),
        ])
    }

    pub fn sample_color(&self, seconds: f64) -> Option<[f32; 4]> {
        let TimelineTrackKind::Color { r, g, b, a } = &self.kind else {
            return None;
        };
        Some([
            sample_float_keys(r, seconds).clamp(0.0, 1.0) as f32,
            sample_float_keys(g, seconds).clamp(0.0, 1.0) as f32,
            sample_float_keys(b, seconds).clamp(0.0, 1.0) as f32,
            sample_float_keys(a, seconds).clamp(0.0, 1.0) as f32,
        ])
    }
}

/// 完整的时间轴定义，作为节点属性存储与编译依据。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineDefinition {
    pub length: f64,
    #[serde(default)]
    pub use_last_keyframe: bool,
    #[serde(default)]
    pub auto_play: bool,
    #[serde(default)]
    pub looping: bool,
    #[serde(default)]
    pub ignore_time_dilation: bool,
    #[serde(default)]
    pub tracks: Vec<TimelineTrack>,
}

impl Default for TimelineDefinition {
    fn default() -> Self {
        Self::parse(DEFAULT_TIMELINE).expect("默认 Timeline 必须合法")
    }
}

impl TimelineDefinition {
    /// 校验时间轴配置、轨道与关键帧的合法性与预算上限。
    pub fn validate(&self) -> Result<(), String> {
        if !(0.0 < self.length && self.length <= MAX_DURATION) || !self.length.is_finite() {
            return Err("时长必须大于 0 且不超过 1000000 秒".into());
        }
        if self.tracks.len() > MAX_TIMELINE_TRACKS {
            return Err(format!("轨道数量不能超过 {MAX_TIMELINE_TRACKS}"));
        }
        let mut ids = BTreeSet::new();
        for track in &self.tracks {
            if track.id.is_empty()
                || track.id.len() > MAX_TRACK_ID_BYTES
                || !track
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                || RESERVED_TIMELINE_PIN_IDS.contains(&track.id.as_str())
            {
                return Err(format!("无效的轨道 ID：{}", track.id));
            }
            if !ids.insert(track.id.as_str()) {
                return Err(format!("轨道 ID 重复：{}", track.id));
            }
            let trimmed_name = track.name.trim();
            if trimmed_name.is_empty() || track.name.len() > MAX_TRACK_NAME_BYTES {
                return Err("轨道名称不能为空且不能超过 128 字节".into());
            }
            match &track.kind {
                TimelineTrackKind::Float { keys } => validate_float_keys(keys)?,
                TimelineTrackKind::Vector { x, y, z } => {
                    validate_float_keys(x)?;
                    validate_float_keys(y)?;
                    validate_float_keys(z)?;
                }
                TimelineTrackKind::Color { r, g, b, a } => {
                    validate_float_keys(r)?;
                    validate_float_keys(g)?;
                    validate_float_keys(b)?;
                    validate_float_keys(a)?;
                }
                TimelineTrackKind::Event { keys } => validate_event_keys(keys)?,
            }
        }
        Ok(())
    }

    /// 解析 `v2;...`（兼容旧 3 字段与 Blender 完整字段）或旧版 `v1;...` 格式。
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_TEXT_BYTES {
            return Err("Timeline 数据超过长度上限".into());
        }
        let trimmed = text.trim();
        if let Some(body) = trimmed.strip_prefix("v2;") {
            let mut sections = body.split('|');
            let header = sections.next().ok_or("缺少 Timeline 头信息")?;
            let mut header_parts = header.split(';');
            let length = header_parts
                .next()
                .ok_or("缺少时长")?
                .trim()
                .parse::<f64>()
                .map_err(|_| "时长必须为有效数值")?;
            let flags_str = header_parts.next().ok_or("缺少标志位")?;
            let mut flags = flags_str.split(',');
            let parse_flag = |part: Option<&str>| -> Result<bool, String> {
                match part.map(str::trim) {
                    Some("1") => Ok(true),
                    Some("0") => Ok(false),
                    _ => Err("Timeline 标志位必须为 0 或 1".into()),
                }
            };
            let use_last_keyframe = parse_flag(flags.next())?;
            let auto_play = parse_flag(flags.next())?;
            let looping = parse_flag(flags.next())?;
            let ignore_time_dilation = parse_flag(flags.next())?;
            let mut tracks = Vec::new();
            for section in sections {
                if section.is_empty() {
                    continue;
                }
                let mut parts = section.splitn(4, ':');
                let tag = parts.next().ok_or("缺少轨道类型")?;
                let id = parts.next().ok_or("缺少轨道 ID")?.to_owned();
                let name = unescape_name(parts.next().ok_or("缺少轨道名称")?)?;
                let payload = parts.next().unwrap_or("");
                let kind = match tag {
                    "F" => TimelineTrackKind::Float {
                        keys: parse_float_keys(payload)?,
                    },
                    "V" => {
                        let mut curves = payload.split('/');
                        let x = parse_float_keys(curves.next().unwrap_or(""))?;
                        let y = parse_float_keys(curves.next().unwrap_or(""))?;
                        let z = parse_float_keys(curves.next().unwrap_or(""))?;
                        TimelineTrackKind::Vector { x, y, z }
                    }
                    "C" => {
                        let mut curves = payload.split('/');
                        let r = parse_float_keys(curves.next().unwrap_or(""))?;
                        let g = parse_float_keys(curves.next().unwrap_or(""))?;
                        let b = parse_float_keys(curves.next().unwrap_or(""))?;
                        let a = parse_float_keys(curves.next().unwrap_or(""))?;
                        TimelineTrackKind::Color { r, g, b, a }
                    }
                    "E" => TimelineTrackKind::Event {
                        keys: parse_event_keys(payload)?,
                    },
                    _ => return Err(format!("未知的轨道类型：{tag}")),
                };
                tracks.push(TimelineTrack { id, name, kind });
            }
            let def = Self {
                length,
                use_last_keyframe,
                auto_play,
                looping,
                ignore_time_dilation,
                tracks,
            };
            def.validate()?;
            return Ok(def);
        }
        if trimmed.starts_with("v1;") {
            let legacy = TimelineCurve::parse(trimmed).map_err(str::to_owned)?;
            let mut keys: Vec<TimelineFloatKey> = legacy
                .keys()
                .iter()
                .map(|k| TimelineFloatKey::linear(k.time, k.value))
                .collect();
            recalculate_handles(&mut keys);
            let def = Self {
                length: legacy.duration(),
                use_last_keyframe: false,
                auto_play: false,
                looping: legacy.looping(),
                ignore_time_dilation: false,
                tracks: vec![TimelineTrack {
                    id: "track_0".into(),
                    name: "NewTrack_0".into(),
                    kind: TimelineTrackKind::Float { keys },
                }],
            };
            def.validate()?;
            return Ok(def);
        }
        Err("不支持的 Timeline 格式（需要 v2;... 或 v1;...）".into())
    }

    /// 序列化为紧凑的 `v2;...` 字符串（保留 Blender 控制柄、插值模式与缓动参数）。
    pub fn encode(&self) -> String {
        let mut out = format!(
            "v2;{};{},{},{},{}",
            self.length,
            u8::from(self.use_last_keyframe),
            u8::from(self.auto_play),
            u8::from(self.looping),
            u8::from(self.ignore_time_dilation),
        );
        for track in &self.tracks {
            out.push('|');
            let escaped = escape_name(&track.name);
            match &track.kind {
                TimelineTrackKind::Float { keys } => {
                    write!(out, "F:{}:{escaped}:", track.id).unwrap();
                    encode_float_keys(&mut out, keys);
                }
                TimelineTrackKind::Vector { x, y, z } => {
                    write!(out, "V:{}:{escaped}:", track.id).unwrap();
                    encode_float_keys(&mut out, x);
                    out.push('/');
                    encode_float_keys(&mut out, y);
                    out.push('/');
                    encode_float_keys(&mut out, z);
                }
                TimelineTrackKind::Color { r, g, b, a } => {
                    write!(out, "C:{}:{escaped}:", track.id).unwrap();
                    encode_float_keys(&mut out, r);
                    out.push('/');
                    encode_float_keys(&mut out, g);
                    out.push('/');
                    encode_float_keys(&mut out, b);
                    out.push('/');
                    encode_float_keys(&mut out, a);
                }
                TimelineTrackKind::Event { keys } => {
                    write!(out, "E:{}:{escaped}:", track.id).unwrap();
                    encode_event_keys(&mut out, keys);
                }
            }
        }
        out
    }

    /// 实际生效的播放总时长：开启 `use_last_keyframe` 时取所有轨道最晚关键帧时间。
    pub fn effective_length(&self) -> f64 {
        if !self.use_last_keyframe {
            return self.length;
        }
        self.tracks
            .iter()
            .filter_map(|track| track.kind.max_key_time())
            .fold(0.0_f64, f64::max)
            .min(self.length)
            .max(0.0)
    }

    /// 生成下一个不重复的轨道 ID 与显示名。
    pub fn next_track_identity(&self, prefix: &str) -> (String, String) {
        let mut index = self.tracks.len();
        loop {
            let id = format!("track_{index}");
            let name = format!("{prefix}_{index}");
            if !self.tracks.iter().any(|t| t.id == id || t.name == name) {
                return (id, name);
            }
            index += 1;
        }
    }

    pub fn has_event_track(&self, pin: &str) -> bool {
        self.tracks
            .iter()
            .any(|t| t.id == pin && matches!(t.kind, TimelineTrackKind::Event { .. }))
    }

    /// 返回区间内被播放头跨越的事件轨道 ID 列表（按触发时间顺序排列）。
    pub fn crossed_events(
        &self,
        from_time: f64,
        to_time: f64,
        forward: bool,
        include_start: bool,
    ) -> Vec<String> {
        let mut hits: Vec<(f64, usize, &str)> = Vec::new();
        for (track_idx, track) in self.tracks.iter().enumerate() {
            let TimelineTrackKind::Event { keys } = &track.kind else {
                continue;
            };
            for key in keys {
                let crossed = if forward {
                    if include_start {
                        key.time >= from_time && key.time <= to_time
                    } else {
                        key.time > from_time && key.time <= to_time
                    }
                } else if include_start {
                    key.time <= from_time && key.time >= to_time
                } else {
                    key.time < from_time && key.time >= to_time
                };
                if crossed {
                    hits.push((key.time, track_idx, track.id.as_str()));
                }
            }
        }
        if forward {
            hits.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        } else {
            hits.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        }
        hits.into_iter().map(|(_, _, id)| id.to_owned()).collect()
    }
}

fn escape_name(name: &str) -> String {
    let mut utf8 = String::with_capacity(name.len());
    for ch in name.chars() {
        match ch {
            '%' | '|' | ':' | ';' | '/' | ',' => {
                write!(utf8, "%{:02X}", ch as u8).unwrap();
            }
            _ => utf8.push(ch),
        }
    }
    utf8
}

fn unescape_name(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err("轨道名称转义不完整".into());
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                .map_err(|_| "轨道名称转义无效")?;
            let value = u8::from_str_radix(hex, 16).map_err(|_| "轨道名称转义无效")?;
            out.push(value);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "轨道名称不是有效的 UTF-8".into())
}

fn parse_f64(part: Option<&str>, err: &str) -> Result<f64, String> {
    part.ok_or_else(|| err.to_owned())?
        .trim()
        .parse::<f64>()
        .map_err(|_| err.to_owned())
}

fn parse_float_keys(payload: &str) -> Result<Vec<TimelineFloatKey>, String> {
    if payload.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut keys = Vec::new();
    let mut needs_handle_recalc = false;
    for item in payload.split(';') {
        if item.is_empty() {
            continue;
        }
        let fields: Vec<&str> = item.split(',').collect();
        if fields.len() < 2 {
            return Err("关键帧格式无效".into());
        }
        let time = parse_f64(fields.first().copied(), "关键帧时间无效")?;
        let value = parse_f64(fields.get(1).copied(), "关键帧值无效")?;
        let interp = match fields.get(2).copied() {
            None => TimelineInterpMode::Linear,
            Some(code) => TimelineInterpMode::from_code(code)?,
        };
        if fields.len() <= 3 {
            needs_handle_recalc = true;
            keys.push(TimelineFloatKey::with_interp(time, value, interp));
        } else {
            if fields.len() < 10 {
                return Err("关键帧控制柄字段不完整".into());
            }
            let easing = TimelineEasingType::from_code(fields[3])?;
            let hlx = parse_f64(fields.get(4).copied(), "左手柄时间无效")?;
            let hly = parse_f64(fields.get(5).copied(), "左手柄值无效")?;
            let hlt = TimelineHandleType::from_code(fields[6])?;
            let hrx = parse_f64(fields.get(7).copied(), "右手柄时间无效")?;
            let hry = parse_f64(fields.get(8).copied(), "右手柄值无效")?;
            let hrt = TimelineHandleType::from_code(fields[9])?;
            let back = if fields.len() >= 11 {
                parse_f64(fields.get(10).copied(), "Back 参数无效")?
            } else {
                DEFAULT_BACK_OVERSHOOT
            };
            let amplitude = if fields.len() >= 12 {
                parse_f64(fields.get(11).copied(), "Amplitude 参数无效")?
            } else {
                0.0
            };
            let period = if fields.len() >= 13 {
                parse_f64(fields.get(12).copied(), "Period 参数无效")?
            } else {
                0.0
            };
            keys.push(TimelineFloatKey {
                time,
                value,
                interp,
                easing,
                handle_left: [hlx, hly],
                handle_left_type: hlt,
                handle_right: [hrx, hry],
                handle_right_type: hrt,
                back,
                amplitude,
                period,
            });
        }
    }
    if needs_handle_recalc {
        recalculate_handles(&mut keys);
    }
    Ok(keys)
}

fn encode_float_keys(out: &mut String, keys: &[TimelineFloatKey]) {
    for (i, key) in keys.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        if key.can_encode_compact() {
            write!(out, "{},{},{}", key.time, key.value, key.interp.code()).unwrap();
        } else {
            write!(
                out,
                "{},{},{},{},{},{},{},{},{},{}",
                key.time,
                key.value,
                key.interp.code(),
                key.easing.code(),
                key.handle_left[0],
                key.handle_left[1],
                key.handle_left_type.code(),
                key.handle_right[0],
                key.handle_right[1],
                key.handle_right_type.code(),
            )
            .unwrap();
            if !key.has_default_dynamic_params() {
                write!(out, ",{},{},{}", key.back, key.amplitude, key.period).unwrap();
            }
        }
    }
}

fn parse_event_keys(payload: &str) -> Result<Vec<TimelineEventKey>, String> {
    if payload.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut keys = Vec::new();
    for item in payload.split(';') {
        if item.is_empty() {
            continue;
        }
        let time = item
            .trim()
            .parse::<f64>()
            .map_err(|_| "事件关键帧时间无效")?;
        keys.push(TimelineEventKey { time });
    }
    Ok(keys)
}

fn encode_event_keys(out: &mut String, keys: &[TimelineEventKey]) {
    for (i, key) in keys.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        write!(out, "{}", key.time).unwrap();
    }
}

fn validate_float_keys(keys: &[TimelineFloatKey]) -> Result<(), String> {
    if keys.len() > MAX_TIMELINE_KEYS {
        return Err(format!("单条曲线关键帧不能超过 {MAX_TIMELINE_KEYS} 个"));
    }
    for key in keys {
        if !(0.0..=MAX_DURATION).contains(&key.time)
            || !key.time.is_finite()
            || !(-MAX_ABS_VALUE..=MAX_ABS_VALUE).contains(&key.value)
            || !key.value.is_finite()
        {
            return Err("关键帧时间须非负有限，值须为有限数".into());
        }
        if !key.handle_left[0].is_finite()
            || !key.handle_left[1].is_finite()
            || !key.handle_right[0].is_finite()
            || !key.handle_right[1].is_finite()
            || !key.back.is_finite()
            || !key.amplitude.is_finite()
            || !key.period.is_finite()
        {
            return Err("关键帧控制柄与缓动参数须为有限数".into());
        }
    }
    if keys.windows(2).any(|pair| pair[0].time >= pair[1].time) {
        return Err("关键帧时间须严格递增".into());
    }
    Ok(())
}

fn validate_event_keys(keys: &[TimelineEventKey]) -> Result<(), String> {
    if keys.len() > MAX_TIMELINE_KEYS {
        return Err(format!("事件轨关键帧不能超过 {MAX_TIMELINE_KEYS} 个"));
    }
    for key in keys {
        if !(0.0..=MAX_DURATION).contains(&key.time) || !key.time.is_finite() {
            return Err("事件关键帧时间须非负有限".into());
        }
    }
    if keys.windows(2).any(|pair| pair[0].time >= pair[1].time) {
        return Err("事件关键帧时间须严格递增".into());
    }
    Ok(())
}

/// 对有序关键帧列表进行 Blender F-Curve 插值采样（支持 Bezier 与全部 13 种插值 + 4 种缓动）。
pub fn sample_float_keys(keys: &[TimelineFloatKey], seconds: f64) -> f64 {
    if keys.is_empty() || !seconds.is_finite() {
        return 0.0;
    }
    let index = keys.partition_point(|key| key.time <= seconds);
    if index == 0 {
        return keys[0].value;
    }
    let before = keys[index - 1];
    let Some(after) = keys.get(index) else {
        return before.value;
    };
    let span = after.time - before.time;
    if span <= 0.0 {
        return before.value;
    }
    let alpha = ((seconds - before.time) / span).clamp(0.0, 1.0);
    match before.interp {
        TimelineInterpMode::Constant => before.value,
        TimelineInterpMode::Linear => before.value + (after.value - before.value) * alpha,
        TimelineInterpMode::Bezier => eval_bezier_segment(before, *after, seconds),
        mode => {
            let eased = eval_easing(mode, before.easing, alpha, before.back, before.amplitude, before.period);
            before.value + (after.value - before.value) * eased
        }
    }
}

/// Blender `correct_bezpart` + 三次贝塞尔曲线精确求值（求解 $B_x(u) = t$ 后求 $B_y(u)$）。
fn eval_bezier_segment(before: TimelineFloatKey, after: TimelineFloatKey, t: f64) -> f64 {
    let p0 = [before.time, before.value];
    let p3 = [after.time, after.value];
    let mut p1 = [before.handle_right[0].max(p0[0]), before.handle_right[1]];
    let mut p2 = [after.handle_left[0].min(p3[0]), after.handle_left[1]];

    // Blender 防止控制柄横向重叠导致曲线回折
    let span = p3[0] - p0[0];
    let d1 = p1[0] - p0[0];
    let d2 = p3[0] - p2[0];
    if d1 + d2 > span && (d1 + d2) > 1e-9 {
        let fac = span / (d1 + d2);
        p1[0] = p0[0] + d1 * fac;
        p1[1] = p0[1] + (p1[1] - p0[1]) * fac;
        p2[0] = p3[0] - d2 * fac;
        p2[1] = p3[1] + (p2[1] - p3[1]) * fac;
    }

    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut u = ((t - p0[0]) / span).clamp(0.0, 1.0);
    for _ in 0..10 {
        let x = cubic_bezier(p0[0], p1[0], p2[0], p3[0], u);
        let err = x - t;
        if err.abs() < 1e-9 {
            break;
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        let dx = cubic_bezier_deriv(p0[0], p1[0], p2[0], p3[0], u);
        if dx.abs() > 1e-9 {
            let next_u = u - err / dx;
            if next_u > lo && next_u < hi {
                u = next_u;
                continue;
            }
        }
        u = 0.5 * (lo + hi);
    }
    cubic_bezier(p0[1], p1[1], p2[1], p3[1], u)
}

#[inline]
fn cubic_bezier(p0: f64, p1: f64, p2: f64, p3: f64, u: f64) -> f64 {
    let inv = 1.0 - u;
    let inv2 = inv * inv;
    let u2 = u * u;
    inv2 * inv * p0 + 3.0 * inv2 * u * p1 + 3.0 * inv * u2 * p2 + u2 * u * p3
}

#[inline]
fn cubic_bezier_deriv(p0: f64, p1: f64, p2: f64, p3: f64, u: f64) -> f64 {
    let inv = 1.0 - u;
    3.0 * inv * inv * (p1 - p0) + 6.0 * inv * u * (p2 - p1) + 3.0 * u * u * (p3 - p2)
}

fn eval_easing(
    mode: TimelineInterpMode,
    easing: TimelineEasingType,
    u: f64,
    back: f64,
    amplitude: f64,
    period: f64,
) -> f64 {
    let resolved = match easing {
        TimelineEasingType::Auto => match mode {
            TimelineInterpMode::Back | TimelineInterpMode::Bounce | TimelineInterpMode::Elastic => {
                TimelineEasingType::EaseOut
            }
            _ => TimelineEasingType::EaseIn,
        },
        other => other,
    };

    let ease_in = |x: f64| -> f64 {
        match mode {
            TimelineInterpMode::Sine => 1.0 - (x * FRAC_PI_2).cos(),
            TimelineInterpMode::Quad => x * x,
            TimelineInterpMode::Cubic => x * x * x,
            TimelineInterpMode::Quart => x * x * x * x,
            TimelineInterpMode::Quint => x * x * x * x * x,
            TimelineInterpMode::Expo => {
                if x <= 0.0 {
                    0.0
                } else {
                    2.0_f64.powf(10.0 * (x - 1.0))
                }
            }
            TimelineInterpMode::Circ => 1.0 - (1.0 - x * x).max(0.0).sqrt(),
            TimelineInterpMode::Back => x * x * ((back + 1.0) * x - back),
            TimelineInterpMode::Bounce => 1.0 - bounce_out(1.0 - x),
            TimelineInterpMode::Elastic => elastic_in(x, amplitude, period),
            _ => x,
        }
    };

    match resolved {
        TimelineEasingType::EaseIn | TimelineEasingType::Auto => ease_in(u),
        TimelineEasingType::EaseOut => 1.0 - ease_in(1.0 - u),
        TimelineEasingType::EaseInOut => {
            if mode == TimelineInterpMode::Back {
                let s = back * 1.525;
                let t = u * 2.0;
                if t < 1.0 {
                    0.5 * (t * t * ((s + 1.0) * t - s))
                } else {
                    let t2 = t - 2.0;
                    0.5 * (t2 * t2 * ((s + 1.0) * t2 + s) + 2.0)
                }
            } else if u < 0.5 {
                0.5 * ease_in(u * 2.0)
            } else {
                1.0 - 0.5 * ease_in((1.0 - u) * 2.0)
            }
        }
    }
}

fn bounce_out(mut x: f64) -> f64 {
    const N1: f64 = 7.5625;
    const D1: f64 = 2.75;
    if x < 1.0 / D1 {
        N1 * x * x
    } else if x < 2.0 / D1 {
        x -= 1.5 / D1;
        N1 * x * x + 0.75
    } else if x < 2.5 / D1 {
        x -= 2.25 / D1;
        N1 * x * x + 0.9375
    } else {
        x -= 2.625 / D1;
        N1 * x * x + 0.984375
    }
}

fn elastic_in(x: f64, amplitude: f64, period: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let p = if period > 1e-4 { period } else { 0.3 };
    let a = if amplitude >= 1.0 { amplitude } else { 1.0 };
    let s = p / (2.0 * PI) * (1.0 / a).asin();
    let t = x - 1.0;
    -(a * 2.0_f64.powf(10.0 * t) * ((t - s) * (2.0 * PI) / p).sin())
}

/// 零分配预检：计算 Timeline 节点动态签名的上界形状，供 `SignatureRecipe::shape_upper` 使用。
pub fn timeline_shape_upper(source: &str) -> Result<SignatureShape, DefinitionError> {
    if source.len() > MAX_TEXT_BYTES {
        return Err(DefinitionError::Budget);
    }
    let fixed_pins: &[(PinDirection, &str, &str)] = &[
        (PinDirection::Input, "play", "Play"),
        (PinDirection::Input, "play_from_start", "Play from Start"),
        (PinDirection::Input, "stop", "Stop"),
        (PinDirection::Input, "reverse", "Reverse"),
        (PinDirection::Input, "reverse_from_end", "Reverse from End"),
        (PinDirection::Input, "set_new_time", "Set New Time"),
        (PinDirection::Input, "new_time", "New Time"),
        (PinDirection::Output, "update", "Update"),
        (PinDirection::Output, "finished", "Finished"),
        (PinDirection::Output, "direction", "Direction"),
    ];
    let mut shape = SignatureShape::default();
    for (dir, id, label) in fixed_pins {
        shape.pins += 1;
        if *dir == PinDirection::Input {
            shape.inputs += 1;
        } else {
            shape.outputs += 1;
        }
        shape.id_bytes += id.len() as u64;
        shape.label_bytes += label.len() as u64;
        shape.generated_work += 1;
    }
    let track_count = MAX_TIMELINE_TRACKS as u64;
    shape.pins += track_count;
    shape.outputs += track_count;
    shape.id_bytes += track_count * MAX_TRACK_ID_BYTES as u64;
    shape.label_bytes += track_count * MAX_TRACK_NAME_BYTES as u64;
    shape.generated_work += track_count + source.len() as u64;
    Ok(shape)
}

// ============================================================================
// 旧版 v1 单曲线结构（保留用于旧数据解析与兼容测试）
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimelineKey {
    pub time: f64,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimelineCurve {
    duration: f64,
    looping: bool,
    keys: Box<[TimelineKey]>,
}

impl TimelineCurve {
    pub fn new(
        duration: f64,
        looping: bool,
        keys: Vec<TimelineKey>,
    ) -> Result<Self, &'static str> {
        if !(0.0 < duration && duration <= MAX_DURATION) {
            return Err("时长必须大于 0 且不超过 1000000 秒");
        }
        if keys.is_empty() || keys.len() > MAX_TIMELINE_KEYS {
            return Err("关键帧数量必须在 1 到 64 之间");
        }
        if keys.iter().any(|key| {
            !(0.0..=duration).contains(&key.time)
                || !(-MAX_ABS_VALUE..=MAX_ABS_VALUE).contains(&key.value)
        }) || keys.windows(2).any(|pair| pair[0].time >= pair[1].time)
        {
            return Err("关键帧时间须严格递增且在时间轴内，值须为有限数");
        }
        Ok(Self {
            duration,
            looping,
            keys: keys.into_boxed_slice(),
        })
    }

    pub fn parse(text: &str) -> Result<Self, &'static str> {
        if text.len() > MAX_TEXT_BYTES {
            return Err("Timeline 文本过长");
        }
        let mut parts = text.split(';').map(str::trim);
        if parts.next() != Some("v1") {
            return Err("格式：v1;时长;clamp 或 loop;时间:值;时间:值");
        }
        let number = |s: &str| s.trim().parse::<f64>().map_err(|_| "请输入有效数值");
        let duration = number(parts.next().ok_or("缺少时长")?)?;
        let looping = match parts.next() {
            Some("loop") => true,
            Some("clamp") => false,
            _ => return Err("模式只能是 clamp 或 loop"),
        };
        let mut keys = Vec::new();
        for part in parts {
            if keys.len() == MAX_TIMELINE_KEYS {
                return Err("关键帧最多 64 个");
            }
            let (time, value) = part.split_once(':').ok_or("关键帧格式应为 时间:值")?;
            keys.push(TimelineKey {
                time: number(time)?,
                value: number(value)?,
            });
        }
        Self::new(duration, looping, keys)
    }

    pub fn encode(&self) -> String {
        let mut text = format!(
            "v1;{:e};{}",
            self.duration,
            if self.looping { "loop" } else { "clamp" }
        );
        for key in &self.keys {
            write!(text, ";{:e}:{:e}", key.time, key.value).expect("String write");
        }
        text
    }

    pub fn duration(&self) -> f64 {
        self.duration
    }
    pub fn looping(&self) -> bool {
        self.looping
    }
    pub fn keys(&self) -> &[TimelineKey] {
        &self.keys
    }

    pub fn sample(&self, seconds: f64) -> Option<f64> {
        if !seconds.is_finite() {
            return None;
        }
        let t = if self.looping {
            let phase = seconds.rem_euclid(self.duration);
            if phase >= self.duration { 0.0 } else { phase }
        } else {
            seconds.clamp(0.0, self.duration)
        };
        let index = self.keys.partition_point(|key| key.time <= t);
        if index == 0 {
            return Some(self.keys[0].value);
        }
        let before = self.keys[index - 1];
        let Some(after) = self.keys.get(index) else {
            return Some(before.value);
        };
        let alpha = (t - before.time) / (after.time - before.time);
        Some(before.value + (after.value - before.value) * alpha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_timeline_parses_and_roundtrips() {
        let def = TimelineDefinition::parse(DEFAULT_TIMELINE).unwrap();
        assert_eq!(def.length, 5.0);
        assert!(!def.looping);
        assert_eq!(def.tracks.len(), 1);
        assert_eq!(def.tracks[0].id, "track_0");
        assert_eq!(def.tracks[0].name, "NewTrack_0");
        assert_eq!(def.tracks[0].sample_float(2.5), Some(0.5));
        let encoded = def.encode();
        assert_eq!(encoded, DEFAULT_TIMELINE);
        assert_eq!(TimelineDefinition::parse(&encoded).unwrap(), def);
    }

    #[test]
    fn legacy_v1_migrates_cleanly() {
        let def = TimelineDefinition::parse("v1;2;loop;0:1;2:5").unwrap();
        assert_eq!(def.length, 2.0);
        assert!(def.looping);
        assert_eq!(def.tracks.len(), 1);
        assert_eq!(def.tracks[0].sample_float(1.0), Some(3.0));
    }

    #[test]
    fn legacy_v2_cubic_migrates_to_bezier_with_auto_clamped_handles() {
        let def = TimelineDefinition::parse("v2;2;0,0,0,0|F:track_0:Smooth:0,0,C;1,1,C;2,0,L")
            .unwrap();
        let TimelineTrackKind::Float { keys } = &def.tracks[0].kind else {
            panic!("expected float track");
        };
        assert_eq!(keys[0].interp, TimelineInterpMode::Bezier);
        assert_eq!(keys[1].handle_left_type, TimelineHandleType::AutoClamped);
        // 极值点 (1, 1) 的 AutoClamped 手柄应水平且不过冲
        assert!((keys[1].handle_left[1] - 1.0).abs() < 1e-6);
        assert!((keys[1].handle_right[1] - 1.0).abs() < 1e-6);
        let mid = sample_float_keys(keys, 0.5);
        assert!((0.0..=1.0).contains(&mid));
    }

    #[test]
    fn blender_fcurve_all_modes_handles_and_easings_roundtrip() {
        let mut keys = Vec::new();
        let all_modes = [
            TimelineInterpMode::Constant,
            TimelineInterpMode::Linear,
            TimelineInterpMode::Bezier,
            TimelineInterpMode::Sine,
            TimelineInterpMode::Quad,
            TimelineInterpMode::Cubic,
            TimelineInterpMode::Quart,
            TimelineInterpMode::Quint,
            TimelineInterpMode::Expo,
            TimelineInterpMode::Circ,
            TimelineInterpMode::Back,
            TimelineInterpMode::Bounce,
            TimelineInterpMode::Elastic,
        ];
        for (i, &mode) in all_modes.iter().enumerate() {
            let mut k = TimelineFloatKey::with_interp(i as f64, (i % 3) as f64, mode);
            k.easing = TimelineEasingType::ALL[i % TimelineEasingType::ALL.len()];
            k.set_handle_type(TimelineHandleType::ALL[i % TimelineHandleType::ALL.len()]);
            if mode == TimelineInterpMode::Back {
                k.back = 2.2;
            }
            if mode == TimelineInterpMode::Elastic {
                k.amplitude = 1.5;
                k.period = 0.4;
            }
            keys.push(k);
        }
        recalculate_handles(&mut keys);
        let def = TimelineDefinition {
            length: 15.0,
            use_last_keyframe: false,
            auto_play: false,
            looping: false,
            ignore_time_dilation: false,
            tracks: vec![TimelineTrack {
                id: "track_0".into(),
                name: "BlenderCurve".into(),
                kind: TimelineTrackKind::Float { keys },
            }],
        };
        let encoded = def.encode();
        let reparsed = TimelineDefinition::parse(&encoded).unwrap();
        assert_eq!(reparsed, def);
        // 采样每个区间中点，确认均为有限数
        for i in 0..all_modes.len() {
            let v = reparsed.tracks[0].sample_float(i as f64 + 0.5).unwrap();
            assert!(v.is_finite(), "mode {:?} sampled non-finite", all_modes[i]);
        }
    }

    #[test]
    fn bezier_handle_drag_aligned_and_free_affect_curve() {
        let mut keys = vec![
            TimelineFloatKey::bezier(0.0, 0.0),
            TimelineFloatKey::bezier(2.0, 1.0),
        ];
        recalculate_handles(&mut keys);
        let baseline = sample_float_keys(&keys, 1.0);
        // 拖高第一个关键帧的右手柄，中点值应明显抬高
        keys[0].drag_handle(true, 0.8, 2.5);
        assert_eq!(keys[0].handle_right_type, TimelineHandleType::Aligned);
        let raised = sample_float_keys(&keys, 1.0);
        assert!(raised > baseline + 0.3);

        // 设为 Free 后，拖动左手柄不影响右手柄
        keys[0].set_handle_type(TimelineHandleType::Free);
        let right_before = keys[0].handle_right;
        keys[0].drag_handle(false, -0.5, -1.0);
        assert_eq!(keys[0].handle_right, right_before);
    }

    #[test]
    fn multi_track_sampling_and_events_work() {
        let mut def = TimelineDefinition::default();
        def.tracks.push(TimelineTrack::new_vector("vec_0", "Offset", 5.0));
        def.tracks.push(TimelineTrack::new_color("col_0", "Tint", 5.0));
        def.tracks.push(TimelineTrack {
            id: "evt_0".into(),
            name: "Trigger".into(),
            kind: TimelineTrackKind::Event {
                keys: vec![TimelineEventKey { time: 1.0 }, TimelineEventKey { time: 3.0 }],
            },
        });
        def.validate().unwrap();
        let vec_mid = def.tracks[1].sample_vector(2.5).unwrap();
        assert!((vec_mid[0] - 0.5).abs() < 0.05);
        assert_eq!(vec_mid[1], 0.0);
        assert_eq!(vec_mid[2], 0.0);
        assert!(def.tracks[2].sample_color(0.0).is_some());
        assert_eq!(def.crossed_events(0.0, 1.5, true, false), vec!["evt_0"]);
        assert_eq!(def.crossed_events(3.5, 2.5, false, false), vec!["evt_0"]);
    }

    #[test]
    fn interpolation_modes_behave_as_expected() {
        let mut keys = vec![
            TimelineFloatKey::with_interp(0.0, 0.0, TimelineInterpMode::Constant),
            TimelineFloatKey::with_interp(1.0, 10.0, TimelineInterpMode::Cubic),
            TimelineFloatKey::with_interp(2.0, 20.0, TimelineInterpMode::Linear),
        ];
        recalculate_handles(&mut keys);
        assert_eq!(sample_float_keys(&keys, 0.9), 0.0);
        // Cubic EaseIn at u=0.5 => 0.125 => 10 + 10 * 0.125 = 11.25
        let mid_cubic = sample_float_keys(&keys, 1.5);
        assert!((mid_cubic - 11.25).abs() < 1e-6);
    }

    #[test]
    fn reserved_and_duplicate_track_ids_are_rejected() {
        let mut def = TimelineDefinition::default();
        def.tracks.push(TimelineTrack::new_float("update", "Bad", 5.0));
        assert!(def.validate().is_err());
        def.tracks.pop();
        def.tracks.push(TimelineTrack::new_float("track_0", "Dup", 5.0));
        assert!(def.validate().is_err());
    }

    #[test]
    fn legacy_curve_endpoints_interpolation_and_looping() {
        let curve = TimelineCurve::parse("v1;1;clamp;0:0;1:1").unwrap();
        assert_eq!(curve.sample(0.75), Some(0.75));
        assert_eq!(curve.sample(0.25), Some(0.25));
        assert_eq!(curve.sample(100.0), Some(1.0));
        assert_eq!(curve.sample(-100.0), Some(0.0));
        assert_eq!(curve.sample(f64::NAN), None);
        let looped = TimelineCurve::parse("v1;1;loop;0:2;1:6").unwrap();
        assert_eq!(looped.sample(1.0), Some(2.0));
        assert_eq!(looped.sample(-0.5), Some(4.0));
        assert_eq!(TimelineCurve::parse(&looped.encode()).unwrap(), looped);
    }
}
