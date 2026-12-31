//! 节点图画布相机：基于 Apple `UIScrollView` / Fluid Interfaces 规范实现。
//!
//! 核心约束：
//! 1. 合法包围盒内的主动拖拽严格保持 1:1 逻辑像素跟手，零 lerp、零惯性尾巴；界内松手清零速度。
//! 2. 越界阻尼仅作用于超出合法包围盒的距离 `abs_over`，采用 iOS 双曲公式
//!    `damped = abs_over * c * d / (d + c * abs_over)`（默认 `c = 0.55`），边界初始斜率严格 ∈ (0, 1)。
//! 3. 边缘回弹统一采用解析解临界阻尼弹簧（`dampingRatio = 1.0`，`omega ∈ [16.0, 20.0]`，
//!    收敛阈值 `< 0.5px` 且 `< 2.0px/s`），未越界轴直接锁定目标并归零速度与拉伸。
//! 4. 拖拽与回弹共用同一 `config.micro_stretch_max` 与连续微拉伸计算，`pivot` 禁止跨 0 瞬时翻边。

use cell_graphics::GraphCameraUniform;
use math::{Rect, Vec2};
use serde::{Deserialize, Serialize};

/// 边缘回弹默认临界阻尼弹簧角频率（rad/s，规范区间 `16.0..=20.0`）。
pub const BOUNCE_SPRING_OMEGA: f32 = 16.0;
/// 边缘回弹角频率下限（rad/s）。
pub const BOUNCE_SPRING_OMEGA_MIN: f32 = 16.0;
/// 边缘回弹角频率上限（rad/s）。
pub const BOUNCE_SPRING_OMEGA_MAX: f32 = 20.0;
/// 边缘回弹位置收敛阈值（`< 0.5px` 归零停帧）。
pub const CAMERA_BOUNCE_STOP_PX: f32 = 0.5;
/// 边缘回弹速度收敛阈值（`< 2.0px/s` 归零停帧）。
pub const CAMERA_BOUNCE_STOP_VEL: f32 = 2.0;
/// 越界弹性拉伸默认强度（`0.24` 对应贴边处约 `1.32x` 局部像素拉伸，向远端平滑衰减至 `1.0x`）。
pub const CAMERA_MICRO_STRETCH_MAX: f32 = 0.24;
/// 越界弹性拉伸强度上限（严格 `< 0.5`，保证弹性逆映射单调可逆无折叠）。
pub const CAMERA_ELASTIC_STRETCH_LIMIT: f32 = 0.45;
/// 弹性拉伸空间衰减指数 `p`（越大越集中于被拉扯的边界，远端越平稳）。
pub const CAMERA_ELASTIC_FALLOFF_EXPONENT: f32 = 2.6;
/// 弹性材料横向泊松收缩系数 `nu`（拉长轴靠近边界处伴随轻微横向收腰，四条视口边界保持严丝合缝）。
pub const CAMERA_ELASTIC_POISSON_RATIO: f32 = 0.14;
/// 弹性拉伸形变区域渐变色叠加默认权重（`0.0..=1.0`）。
pub const CAMERA_ELASTIC_TINT_WEIGHT: f32 = 0.45;
/// 弹性拉伸形变区域渐变色默认坡度/衰减指数（`0.5..=6.0`，越大越紧贴边界）。
pub const CAMERA_ELASTIC_TINT_SLOPE: f32 = 2.0;
/// 弹性拉伸形变区域外侧过渡默认渐变色（sRGB `0..=1`，`#47ADF5`）。
pub const CAMERA_ELASTIC_TINT_OUTER_RGB: [f32; 3] = [0.28, 0.68, 0.96];
/// 弹性拉伸形变区域贴边峰值默认渐变色（sRGB `0..=1`，`#9C69F7`）。
pub const CAMERA_ELASTIC_TINT_INNER_RGB: [f32; 3] = [0.61, 0.41, 0.97];
/// Apple `UIScrollView` 默认越界双曲阻尼系数 `c`（边界初始斜率，严格 ∈ (0, 1)）。
pub const CAMERA_RUBBER_BAND_COEFF: f32 = 0.55;

/// Edge-anchored nonlinear elastic membrane stretch transform when overscrolled past legal pan bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasStretchTransform {
    /// Edge anchor in logical viewport pixels (`0.0` for min edge, `viewport_size` for max edge).
    pub pivot: Vec2,
    /// Approximate peak stretch indicator (`1.0 + |pull|`) kept for compatibility and telemetry.
    pub scale: Vec2,
    /// Signed elastic pull strength per axis in `[-CAMERA_ELASTIC_STRETCH_LIMIT, CAMERA_ELASTIC_STRETCH_LIMIT]`.
    /// - `pull > 0`: overscrolled past min boundary (left / top, anchored at `u = 0`), strongest stretch at `u = 0`.
    /// - `pull < 0`: overscrolled past max boundary (right / bottom, anchored at `u = 1`), strongest stretch at `u = 1`.
    pub pull: Vec2,
    /// Logical viewport size `(w, h)` used to normalize screen coordinates into `[0, 1]^2` UV space.
    pub viewport_size: Vec2,
}

impl CanvasStretchTransform {
    pub const IDENTITY: Self = Self {
        pivot: Vec2::ZERO,
        scale: Vec2::new(1.0, 1.0),
        pull: Vec2::ZERO,
        viewport_size: Vec2::ZERO,
    };

    #[inline]
    pub fn is_identity(&self) -> bool {
        self.pull.x.abs() <= 1.0e-5 && self.pull.y.abs() <= 1.0e-5
    }
}

/// 1D elastic membrane inverse warp (`out_u -> src_u`) with power-law decay away from the pulled boundary.
#[inline]
fn elastic_axis_inv(u: f32, pull: f32) -> f32 {
    let a = pull.clamp(-CAMERA_ELASTIC_STRETCH_LIMIT, CAMERA_ELASTIC_STRETCH_LIMIT);
    if a.abs() <= 1.0e-6 {
        return u;
    }
    let p = CAMERA_ELASTIC_FALLOFF_EXPONENT;
    if a > 0.0 {
        if u <= 0.0 {
            u * (1.0 - a)
        } else if u >= 1.0 {
            u - a / p
        } else {
            u - (a / p) * (1.0 - (1.0 - u).powf(p))
        }
    } else {
        let s = -a;
        if u <= 0.0 {
            u + s / p
        } else if u >= 1.0 {
            1.0 + (u - 1.0) * (1.0 - s)
        } else {
            u + (s / p) * (1.0 - u.powf(p))
        }
    }
}

/// Derivative `d(src_u)/d(out_u)` of [`elastic_axis_inv`], strictly in `[1 - |pull|, 1]`.
#[inline]
fn elastic_axis_inv_deriv(u: f32, pull: f32) -> f32 {
    let a = pull.clamp(-CAMERA_ELASTIC_STRETCH_LIMIT, CAMERA_ELASTIC_STRETCH_LIMIT);
    if a.abs() <= 1.0e-6 {
        return 1.0;
    }
    let pm1 = CAMERA_ELASTIC_FALLOFF_EXPONENT - 1.0;
    if a > 0.0 {
        if u <= 0.0 {
            1.0 - a
        } else if u >= 1.0 {
            1.0
        } else {
            1.0 - a * (1.0 - u).powf(pm1)
        }
    } else {
        let s = -a;
        if u <= 0.0 {
            1.0
        } else if u >= 1.0 {
            1.0 - s
        } else {
            1.0 - s * u.powf(pm1)
        }
    }
}

/// Local tensile strain `epsilon(u) in [0, |pull|]`: maximum at the pulled edge, zero at the far edge.
#[inline]
fn elastic_axis_strain(u: f32, pull: f32) -> f32 {
    let a = pull.clamp(-CAMERA_ELASTIC_STRETCH_LIMIT, CAMERA_ELASTIC_STRETCH_LIMIT);
    if a.abs() <= 1.0e-6 {
        return 0.0;
    }
    let pm1 = CAMERA_ELASTIC_FALLOFF_EXPONENT - 1.0;
    let uc = u.clamp(0.0, 1.0);
    if a > 0.0 {
        a * (1.0 - uc).powf(pm1)
    } else {
        (-a) * uc.powf(pm1)
    }
}

/// Sealed Poisson transverse offset (`0` at `t <= 0` and `t >= 1` so viewport borders never tear).
#[inline]
fn elastic_poisson_offset(t: f32, cross_strain: f32) -> f32 {
    if t <= 0.0 || t >= 1.0 || cross_strain <= 1.0e-6 {
        return 0.0;
    }
    CAMERA_ELASTIC_POISSON_RATIO * cross_strain * (t - 0.5) * 4.0 * t * (1.0 - t)
}

/// 1D forward warp (`src_u -> out_u`) inverting [`elastic_axis_inv`] via 5 Newton-Raphson iterations.
#[inline]
fn elastic_axis_fwd(src: f32, pull: f32) -> f32 {
    let a = pull.clamp(-CAMERA_ELASTIC_STRETCH_LIMIT, CAMERA_ELASTIC_STRETCH_LIMIT);
    if a.abs() <= 1.0e-6 {
        return src;
    }
    let mut u = src;
    for _ in 0..5 {
        let f = elastic_axis_inv(u, a) - src;
        let df = elastic_axis_inv_deriv(u, a).max(0.1);
        u -= f / df;
    }
    u
}

/// Full 2D inverse elastic warp (`out_uv -> src_uv`), matching `ELASTIC_STRETCH_WGSL` verbatim.
#[inline]
pub fn elastic_inverse_uv(out_uv: Vec2, pull: Vec2) -> Vec2 {
    let u_base = elastic_axis_inv(out_uv.x, pull.x);
    let v_base = elastic_axis_inv(out_uv.y, pull.y);
    let eps_x = elastic_axis_strain(out_uv.x, pull.x);
    let eps_y = elastic_axis_strain(out_uv.y, pull.y);
    Vec2::new(
        u_base + elastic_poisson_offset(u_base, eps_y),
        v_base + elastic_poisson_offset(v_base, eps_x),
    )
}

/// Full 2D forward elastic warp (`src_uv -> out_uv`), inverting [`elastic_inverse_uv`].
#[inline]
pub fn elastic_forward_uv(src_uv: Vec2, pull: Vec2) -> Vec2 {
    let mut out = Vec2::new(
        elastic_axis_fwd(src_uv.x, pull.x),
        elastic_axis_fwd(src_uv.y, pull.y),
    );
    // 3 fixed-point refinements remove the small Poisson cross-coupling (< 1e-5 UV error).
    for _ in 0..3 {
        let eps_x = elastic_axis_strain(out.x, pull.x);
        let eps_y = elastic_axis_strain(out.y, pull.y);
        let u_base = elastic_axis_inv(out.x, pull.x);
        let v_base = elastic_axis_inv(out.y, pull.y);
        let target_u = src_uv.x - elastic_poisson_offset(u_base, eps_y);
        let target_v = src_uv.y - elastic_poisson_offset(v_base, eps_x);
        out.x = elastic_axis_fwd(target_u, pull.x);
        out.y = elastic_axis_fwd(target_v, pull.y);
    }
    out
}

#[inline]
fn vec2_is_finite(v: Vec2) -> bool {
    v.x.is_finite() && v.y.is_finite()
}

#[inline]
fn clamp_pan(pan: Vec2, pan_bounds: Option<(Vec2, Vec2)>) -> Vec2 {
    let Some((min_pan, max_pan)) = pan_bounds else {
        return pan;
    };
    if !vec2_is_finite(min_pan) || !vec2_is_finite(max_pan) || !vec2_is_finite(pan) {
        return pan;
    }
    let (lo_x, hi_x) = if min_pan.x <= max_pan.x {
        (min_pan.x, max_pan.x)
    } else {
        (max_pan.x, min_pan.x)
    };
    let (lo_y, hi_y) = if min_pan.y <= max_pan.y {
        (min_pan.y, max_pan.y)
    } else {
        (max_pan.y, min_pan.y)
    };
    Vec2::new(pan.x.clamp(lo_x, hi_x), pan.y.clamp(lo_y, hi_y))
}

fn step_critically_damped_axis_with_thresholds(
    pos: &mut f32,
    velocity: &mut f32,
    target: f32,
    omega: f32,
    stop_epsilon: f32,
    stop_velocity: f32,
    dt: f32,
) -> bool {
    let x = *pos - target;
    let vel = *velocity;
    if x.abs() <= stop_epsilon && vel.abs() <= stop_velocity {
        *pos = target;
        *velocity = 0.0;
        return false;
    }
    let exp = (-omega * dt).exp();
    let next_x = (x + (vel + omega * x) * dt) * exp;
    let next_v = (vel - omega * (vel + omega * x) * dt) * exp;
    if next_x.abs() <= stop_epsilon && next_v.abs() <= stop_velocity {
        *pos = target;
        *velocity = 0.0;
        return true;
    }
    *pos = target + next_x;
    *velocity = next_v;
    true
}

/// Platform scroll gesture phase (aligned with macOS trackpad `NSEventPhase` / momentum).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollPhase {
    #[default]
    Discrete,
    MayBegin,
    Began,
    Changed,
    Ended,
    Momentum,
    Cancelled,
}

/// 相机缩放区间、边界留白、iOS 双曲越界阻尼、临界阻尼回弹与边缘自动平移配置。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphCameraConfig {
    pub min_zoom: f32,
    pub max_zoom: f32,
    /// 内容包围盒四周留白（世界单位）。
    pub content_padding_world: f32,
    /// 兼容旧预设 JSON 的历史刚度字段（当前阻尼由 `rubber_band_coeff` 与 `max_overscroll_px` 决定）。
    pub rubber_band_stiffness_px: f32,
    /// iOS 双曲越界阻尼系数 `c`（默认 `0.55`，严格钳位在 `(0, 1)`，即边界处初始斜率）。
    pub rubber_band_coeff: f32,
    /// 单轴最大渲染越界渐近距离 `d`（逻辑像素）。
    pub max_overscroll_px: f32,
    /// 解析解临界阻尼弹簧角频率 `omega`（rad/s，规范区间 `16.0..=20.0`，默认 `16.0`）。
    pub bounce_spring_omega: f32,
    /// 是否启用越界边缘微缩放拉伸。
    pub micro_stretch_enabled: bool,
    /// 越界弹性拉伸最大幅度（`0.0..=0.45`，默认 `0.24`，拖拽与回弹严格共用）。
    pub micro_stretch_max: f32,
    /// 是否在弹性拉伸形变区域叠加渐变色（默认开启）。
    pub elastic_tint_enabled: bool,
    /// 形变区域渐变色叠加权重（`0.0..=1.0`，默认 `0.45`）。
    pub elastic_tint_weight: f32,
    /// 形变区域渐变色坡度指数（`0.5..=6.0`，默认 `2.0`，越小越平缓扩散、越大越紧贴边缘）。
    pub elastic_tint_slope: f32,
    /// 形变区域外侧过渡渐变色（sRGB `0..=1`）。
    pub elastic_tint_outer_color: [f32; 3],
    /// 形变区域贴边峰值渐变色（sRGB `0..=1`）。
    pub elastic_tint_inner_color: [f32; 3],
    /// 减弱动态模式：禁用越界微拉伸，并在松手后立即贴回合法边界（零回弹动画）。
    #[serde(default)]
    pub reduced_motion: bool,
    /// 拖拽节点触发边缘自动平移的响应带宽度（逻辑像素）。
    pub edge_auto_pan_margin_px: f32,
    /// 边缘自动平移最大速度（逻辑像素/秒）。
    pub edge_auto_pan_max_speed_px: f32,
}

impl Default for GraphCameraConfig {
    fn default() -> Self {
        Self {
            min_zoom: 0.12,
            max_zoom: 4.0,
            content_padding_world: 220.0,
            rubber_band_stiffness_px: 96.0,
            rubber_band_coeff: CAMERA_RUBBER_BAND_COEFF,
            max_overscroll_px: 140.0,
            bounce_spring_omega: BOUNCE_SPRING_OMEGA,
            micro_stretch_enabled: true,
            micro_stretch_max: CAMERA_MICRO_STRETCH_MAX,
            elastic_tint_enabled: true,
            elastic_tint_weight: CAMERA_ELASTIC_TINT_WEIGHT,
            elastic_tint_slope: CAMERA_ELASTIC_TINT_SLOPE,
            elastic_tint_outer_color: CAMERA_ELASTIC_TINT_OUTER_RGB,
            elastic_tint_inner_color: CAMERA_ELASTIC_TINT_INNER_RGB,
            reduced_motion: false,
            edge_auto_pan_margin_px: 48.0,
            edge_auto_pan_max_speed_px: 520.0,
        }
    }
}

/// 画布相机状态：分离未受限的 `raw_pan` 与阻尼渲染用的 `render_pan`。
#[derive(Clone, Copy, Debug)]
pub struct GraphCamera {
    /// 未阻尼的原始目标平移（世界原点在视口内的逻辑像素偏移）。
    pub raw_pan: Vec2,
    /// 经越界阻尼/回弹后的实际渲染与命中检测平移。
    pub render_pan: Vec2,
    /// 当前缩放倍率（`1.0` = 100%）。
    pub zoom: f32,
    /// 当前平移速度（逻辑像素/秒；仅越界轴在松手回弹时继承，界内轴恒归零）。
    pub pan_velocity: Vec2,
    /// 用户是否处于主动拖拽或触控板双指滚动手势中。
    pub gesture_active: bool,
    /// 系统惯性滚动（如 macOS `ScrollMomentum`）是否活跃。
    pub os_momentum_active: bool,
    /// 越界边缘微拉伸变换（同时作用于节点/引脚/连线/文字/背景网格）。
    pub stretch: CanvasStretchTransform,
    /// 相机配置项。
    pub config: GraphCameraConfig,
    /// 最近一次布局/拖拽计算得到的各轴渲染越界向量（界内轴为 `0.0`，用于界内松手严格清零速度）。
    last_overscroll: Vec2,
    /// 系统惯性滚动阶段中，各轴是否已撞击边界并交由临界阻尼回弹接管（`[x, y]`）。
    /// 接管后忽略该轴后续继续向外的 OS 惯性尾流，避免弹簧与惯性逐帧互搏或二次反弹。
    os_momentum_arrested: [bool; 2],
    /// 缩放期间抑制边界回弹与弹性拉伸，直到用户下一次主动平移拖拽/滑动再重新武装。
    suppress_bounce_until_pan: bool,
}

impl Default for GraphCamera {
    fn default() -> Self {
        Self::new(GraphCameraConfig::default())
    }
}

impl GraphCamera {
    pub fn new(config: GraphCameraConfig) -> Self {
        Self {
            raw_pan: Vec2::ZERO,
            render_pan: Vec2::ZERO,
            zoom: 1.0,
            pan_velocity: Vec2::ZERO,
            gesture_active: false,
            os_momentum_active: false,
            stretch: CanvasStretchTransform::IDENTITY,
            config,
            last_overscroll: Vec2::ZERO,
            os_momentum_arrested: [false; 2],
            suppress_bounce_until_pan: false,
        }
    }

    /// World-space top-left origin currently at screen `(0, 0)`.
    #[inline]
    pub fn view_origin_world(&self) -> Vec2 {
        -self.render_pan / self.zoom.max(1.0e-4)
    }

    /// Transforms a world point to unwarped viewport-local screen logical pixels
    /// (used for scene-layer GPU rendering before the fullscreen elastic pixel-stretch pass).
    #[inline]
    pub fn world_to_screen_unwarped(&self, world: Vec2) -> Vec2 {
        world * self.zoom + self.render_pan
    }

    /// Transforms a world point to viewport-local screen logical pixels (including nonlinear elastic stretch).
    #[inline]
    pub fn world_to_screen(&self, world: Vec2) -> Vec2 {
        let base = self.world_to_screen_unwarped(world);
        if !self.stretch.is_identity()
            && self.stretch.viewport_size.x > 1.0
            && self.stretch.viewport_size.y > 1.0
        {
            let vp = self.stretch.viewport_size;
            let src_uv = Vec2::new(base.x / vp.x, base.y / vp.y);
            let out_uv = elastic_forward_uv(src_uv, self.stretch.pull);
            Vec2::new(out_uv.x * vp.x, out_uv.y * vp.y)
        } else {
            base
        }
    }

    /// Transforms a viewport-local screen logical pixel point to world space (inverting nonlinear elastic stretch).
    #[inline]
    pub fn screen_to_world(&self, screen: Vec2) -> Vec2 {
        let unstretched = if !self.stretch.is_identity()
            && self.stretch.viewport_size.x > 1.0
            && self.stretch.viewport_size.y > 1.0
        {
            let vp = self.stretch.viewport_size;
            let out_uv = Vec2::new(screen.x / vp.x, screen.y / vp.y);
            let src_uv = elastic_inverse_uv(out_uv, self.stretch.pull);
            Vec2::new(src_uv.x * vp.x, src_uv.y * vp.y)
        } else {
            screen
        };
        (unstretched - self.render_pan) / self.zoom.max(1.0e-4)
    }

    /// 计算当前视口对应的保守世界空间可见矩形（含安全外扩边距）。
    /// 二维非线性弹性形变存在跨轴泊松耦合，因此需反变换视口四个角点并取分量极值。
    #[inline]
    pub fn visible_world_rect(&self, viewport_size: Vec2, margin_world: f32) -> Rect {
        let m = if margin_world.is_finite() {
            margin_world.max(0.0)
        } else {
            0.0
        };
        if self.stretch.is_identity() {
            let min = self.screen_to_world(Vec2::ZERO) - Vec2::splat(m);
            let max = self.screen_to_world(viewport_size) + Vec2::splat(m);
            return Rect::from_min_max(min, max);
        }
        let corners = [
            self.screen_to_world(Vec2::ZERO),
            self.screen_to_world(Vec2::new(viewport_size.x, 0.0)),
            self.screen_to_world(Vec2::new(0.0, viewport_size.y)),
            self.screen_to_world(viewport_size),
        ];
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for c in corners {
            min_x = min_x.min(c.x);
            min_y = min_y.min(c.y);
            max_x = max_x.max(c.x);
            max_y = max_y.max(c.y);
        }
        Rect::from_min_max(
            Vec2::new(min_x - m, min_y - m),
            Vec2::new(max_x + m, max_y + m),
        )
    }

    /// Computes legal pan bounds `[min_pan, max_pan]` from the content bounding box + padding.
    /// Small graphs stay inside the viewport; large graphs can pan smoothly from edge to edge.
    pub fn compute_pan_bounds(
        &self,
        viewport_size: Vec2,
        content_bounds_world: Option<Rect>,
    ) -> Option<(Vec2, Vec2)> {
        let content = content_bounds_world?;
        if viewport_size.x <= 1.0 || viewport_size.y <= 1.0 {
            return None;
        }
        let pad = self.config.content_padding_world;
        let padded = Rect::from_min_max(
            content.min - Vec2::splat(pad),
            content.max + Vec2::splat(pad),
        );
        let zoom = self.zoom.max(1.0e-4);

        let axis = |vp: f32, world_min: f32, world_max: f32| -> (f32, f32) {
            let a = -world_min * zoom;
            let b = vp - world_max * zoom;
            (a.min(b), a.max(b))
        };
        let (min_x, max_x) = axis(viewport_size.x, padded.min.x, padded.max.x);
        let (min_y, max_y) = axis(viewport_size.y, padded.min.y, padded.max.y);
        Some((Vec2::new(min_x, min_y), Vec2::new(max_x, max_y)))
    }

    /// Apple `UIScrollView` 双曲阻尼映射：
    /// - 合法包围盒 `[min_b, max_b]` 内严格 1:1 透传（零阻尼、零 lerp）。
    /// - 仅对越界距离 `abs_over` 应用 `damped = abs_over * c * d / (d + c * abs_over)`，
    ///   边界处初始斜率恒为 `c ∈ (0, 1)`（默认 `0.55`），渐近上限为 `d = max_over`，严禁斜率 > 1。
    pub(crate) fn map_asymptotic_axis(
        raw: f32,
        min_b: f32,
        max_b: f32,
        coeff: f32,
        max_over: f32,
    ) -> f32 {
        if raw >= min_b && raw <= max_b {
            return raw;
        }
        let (edge, over) = if raw > max_b {
            (max_b, raw - max_b)
        } else {
            (min_b, raw - min_b)
        };
        let sign = over.signum();
        let abs_over = over.abs();
        let c = if coeff.is_finite() {
            coeff.clamp(0.05, 0.95)
        } else {
            CAMERA_RUBBER_BAND_COEFF
        };
        let d = if max_over.is_finite() {
            max_over.max(1.0)
        } else {
            140.0
        };
        // Apple UIScrollView 双曲阻尼（改写为抗溢出等价形式）：f'(0) = c ∈ (0, 1)，lim_{x->∞} f(x) = d
        let damped = d / (d / (c * abs_over).max(1.0e-6) + 1.0);
        edge + sign * damped
    }

    /// 双曲阻尼逆映射：将已阻尼的越界渲染位移 `rendered_over` 反推为等效 `raw_over`，
    /// 保证越界回弹途中重新抓取时再送入 `map_asymptotic_axis` 与当前画面完全连续，不发生二次阻尼跳变。
    #[inline]
    fn inverse_asymptotic_over(rendered_over: f32, coeff: f32, max_over: f32) -> f32 {
        if !rendered_over.is_finite() || rendered_over.abs() <= 1.0e-4 {
            return 0.0;
        }
        let c = if coeff.is_finite() {
            coeff.clamp(0.05, 0.95)
        } else {
            CAMERA_RUBBER_BAND_COEFF
        };
        let d = if max_over.is_finite() {
            max_over.max(1.0)
        } else {
            140.0
        };
        let sign = rendered_over.signum();
        let abs_damped = rendered_over.abs().min(d * 0.995);
        let raw_abs = (abs_damped * d) / (c * (d - abs_damped).max(d * 0.005));
        sign * raw_abs
    }

    /// 按当前越界状态反推连续 `raw_pan`，避免越界中重抓产生二次阻尼位置回跳。
    fn sync_raw_pan_for_regrab(&mut self) {
        let coeff = self.config.rubber_band_coeff;
        let max_over = self.config.max_overscroll_px;
        let edge = self.render_pan - self.last_overscroll;
        let raw_over_x = Self::inverse_asymptotic_over(self.last_overscroll.x, coeff, max_over);
        let raw_over_y = Self::inverse_asymptotic_over(self.last_overscroll.y, coeff, max_over);
        self.raw_pan = Vec2::new(edge.x + raw_over_x, edge.y + raw_over_y);
    }

    /// 拖拽与回弹共用同一单轴微拉伸计算：
    /// - 统一使用 `self.config.micro_stretch_max`，杜绝拖拽与回弹切档跳变；
    /// - 未越界或已收敛（`|over| <= CAMERA_BOUNCE_STOP_PX`）时 `scale = 1.0` 且保留原 `pivot`，
    ///   禁止跨 0 时瞬时翻边；
    /// - 从收敛阈值处连续起幅，保证 `C⁰` 平滑无突变。
    #[inline]
    fn compute_axis_stretch(
        over: f32,
        edge_extent: f32,
        prev_pivot: f32,
        max_over: f32,
        stretch_max: f32,
    ) -> (f32, f32, f32) {
        let abs_over = over.abs();
        if abs_over <= CAMERA_BOUNCE_STOP_PX {
            return (prev_pivot, 1.0, 0.0);
        }
        let denom = (max_over.max(1.0) - CAMERA_BOUNCE_STOP_PX).max(1.0);
        let frac = ((abs_over - CAMERA_BOUNCE_STOP_PX) / denom).clamp(0.0, 1.0);
        let pivot = if over > 0.0 { 0.0 } else { edge_extent };
        let amp = stretch_max.clamp(0.0, CAMERA_ELASTIC_STRETCH_LIMIT);
        let mag = amp * frac;
        let pull = if over > 0.0 { mag } else { -mag };
        (pivot, 1.0 + mag, pull)
    }

    /// 根据当前两轴越界量 `over` 刷新 `self.stretch`（拖拽与回弹共用同一入口）。
    fn update_stretch_from_overscroll(&mut self, over: Vec2, viewport_size: Vec2) {
        if !self.config.micro_stretch_enabled || self.config.reduced_motion {
            self.stretch = CanvasStretchTransform::IDENTITY;
            return;
        }
        let (px, sx, pull_x) = Self::compute_axis_stretch(
            over.x,
            viewport_size.x,
            self.stretch.pivot.x,
            self.config.max_overscroll_px,
            self.config.micro_stretch_max,
        );
        let (py, sy, pull_y) = Self::compute_axis_stretch(
            over.y,
            viewport_size.y,
            self.stretch.pivot.y,
            self.config.max_overscroll_px,
            self.config.micro_stretch_max,
        );
        self.stretch = CanvasStretchTransform {
            pivot: Vec2::new(px, py),
            scale: Vec2::new(sx, sy),
            pull: Vec2::new(pull_x, pull_y),
            viewport_size,
        };
    }

    fn update_render_pan_and_stretch(&mut self, viewport_size: Vec2, bounds: Option<(Vec2, Vec2)>) {
        if let Some((min_b, max_b)) = bounds {
            self.render_pan = Vec2::new(
                Self::map_asymptotic_axis(
                    self.raw_pan.x,
                    min_b.x,
                    max_b.x,
                    self.config.rubber_band_coeff,
                    self.config.max_overscroll_px,
                ),
                Self::map_asymptotic_axis(
                    self.raw_pan.y,
                    min_b.y,
                    max_b.y,
                    self.config.rubber_band_coeff,
                    self.config.max_overscroll_px,
                ),
            );
            let over = self.render_pan - clamp_pan(self.render_pan, Some((min_b, max_b)));
            self.last_overscroll = over;
            self.update_stretch_from_overscroll(over, viewport_size);
        } else {
            self.render_pan = self.raw_pan;
            self.last_overscroll = Vec2::ZERO;
            self.stretch = CanvasStretchTransform::IDENTITY;
        }
    }

    /// 限制越界轴向外发射速度，确保解析解临界阻尼弹簧的峰值位移严格不超过 `max_overscroll_px`：
    /// 对临界阻尼弹簧 `x_peak = (|x0| + |v0|/omega) * exp(-|v0| / (|v0| + omega*|x0|))`，
    /// 当向外速度 `|v0| <= (max_over - |x0|)^+ * omega` 时，数学上保证 `x_peak <= max_over`。
    #[inline]
    fn cap_outward_velocity(over: f32, vel: f32, max_over: f32, omega: f32) -> f32 {
        if over.abs() <= 1.0e-4 || vel * over <= 0.0 {
            return vel;
        }
        let headroom = (max_over.max(1.0) - over.abs()).max(0.0);
        let max_outward = headroom * omega;
        if over > 0.0 {
            vel.min(max_outward)
        } else {
            vel.max(-max_outward)
        }
    }

    /// 开始交互式平移拖拽手势（若正处于越界回弹中，通过双曲逆映射保持连续接管，不发生二次阻尼跳变）。
    pub fn begin_pan_drag(&mut self) {
        self.gesture_active = true;
        self.os_momentum_active = false;
        self.os_momentum_arrested = [false; 2];
        self.pan_velocity = Vec2::ZERO;
        self.sync_raw_pan_for_regrab();
    }

    /// 应用交互式平移增量（逻辑像素）：
    /// - 界内轴严格 1:1 逻辑像素跟手（零 lerp），且直接归零该轴 `pan_velocity`；
    /// - 仅在越界轴上跟踪渲染速度供松手回弹平滑衔接，并按剩余越界余量限幅防止高速甩手冲破 `max_overscroll_px`。
    pub fn apply_pan_drag(
        &mut self,
        delta_px: Vec2,
        dt: f32,
        viewport_size: Vec2,
        bounds: Option<(Vec2, Vec2)>,
    ) {
        if !vec2_is_finite(delta_px) || !vec2_is_finite(viewport_size) {
            return;
        }
        let dt = if dt.is_finite() { dt } else { 0.0 };
        self.gesture_active = true;
        self.os_momentum_arrested = [false; 2];
        if delta_px.length_squared() > 1.0e-8 {
            self.suppress_bounce_until_pan = false;
        }
        self.raw_pan += delta_px;
        let prev_render = self.render_pan;
        self.update_render_pan_and_stretch(viewport_size, bounds);
        let overscrolled_x = self.last_overscroll.x.abs() > 1.0e-4;
        let overscrolled_y = self.last_overscroll.y.abs() > 1.0e-4;
        let omega = self
            .config
            .bounce_spring_omega
            .clamp(BOUNCE_SPRING_OMEGA_MIN, BOUNCE_SPRING_OMEGA_MAX);
        if dt > 1.0e-4 {
            let inst_vel = (self.render_pan - prev_render) / dt;
            // 仅越界轴平滑累计释放初速并按余量限幅；界内轴严格清零，杜绝松手后携带旧速度漂移。
            self.pan_velocity.x = if overscrolled_x {
                Self::cap_outward_velocity(
                    self.last_overscroll.x,
                    self.pan_velocity.x * 0.65 + inst_vel.x * 0.35,
                    self.config.max_overscroll_px,
                    omega,
                )
            } else {
                0.0
            };
            self.pan_velocity.y = if overscrolled_y {
                Self::cap_outward_velocity(
                    self.last_overscroll.y,
                    self.pan_velocity.y * 0.65 + inst_vel.y * 0.35,
                    self.config.max_overscroll_px,
                    omega,
                )
            } else {
                0.0
            };
        } else {
            if !overscrolled_x {
                self.pan_velocity.x = 0.0;
            }
            if !overscrolled_y {
                self.pan_velocity.y = 0.0;
            }
        }
    }

    /// 结束交互式平移拖拽手势：
    /// 界内松手直接清零 `pan_velocity`（严禁带着旧速度跑弹簧）；仅越界轴保留释放速度进入回弹。
    pub fn end_pan_drag(&mut self) {
        self.gesture_active = false;
        self.raw_pan = self.render_pan;
        if self.last_overscroll.x.abs() <= 1.0e-4 {
            self.pan_velocity.x = 0.0;
        }
        if self.last_overscroll.y.abs() <= 1.0e-4 {
            self.pan_velocity.y = 0.0;
        }
        if self.last_overscroll.length_squared() <= 1.0e-8 {
            self.pan_velocity = Vec2::ZERO;
            self.stretch = CanvasStretchTransform::IDENTITY;
        }
    }

    /// 处理触控板 / 鼠标滚轮平移增量，区分 `Began` / `Changed` / `Ended` / `Momentum` / `Discrete`。
    pub fn handle_scroll(
        &mut self,
        delta_px: Vec2,
        phase: ScrollPhase,
        dt: f32,
        viewport_size: Vec2,
        bounds: Option<(Vec2, Vec2)>,
    ) {
        match phase {
            ScrollPhase::MayBegin | ScrollPhase::Began => {
                self.gesture_active = true;
                self.os_momentum_active = false;
                self.os_momentum_arrested = [false; 2];
                self.sync_raw_pan_for_regrab();
                self.pan_velocity = Vec2::ZERO;
            }
            ScrollPhase::Changed => {
                self.gesture_active = true;
                self.os_momentum_active = false;
                self.os_momentum_arrested = [false; 2];
                self.apply_pan_drag(delta_px, dt, viewport_size, bounds);
            }
            ScrollPhase::Ended | ScrollPhase::Cancelled => {
                self.gesture_active = false;
                self.os_momentum_active = false;
                self.os_momentum_arrested = [false; 2];
                self.raw_pan = self.render_pan;
                if self.last_overscroll.x.abs() <= 1.0e-4 {
                    self.pan_velocity.x = 0.0;
                }
                if self.last_overscroll.y.abs() <= 1.0e-4 {
                    self.pan_velocity.y = 0.0;
                }
                if self.last_overscroll.length_squared() <= 1.0e-8 {
                    self.stretch = CanvasStretchTransform::IDENTITY;
                }
            }
            ScrollPhase::Momentum => {
                self.gesture_active = false;
                self.os_momentum_active = true;
                if delta_px.length_squared() > 1.0e-8 {
                    self.suppress_bounce_until_pan = false;
                }
                let Some((min_b, max_b)) = bounds else {
                    self.raw_pan += delta_px;
                    self.render_pan = self.raw_pan;
                    self.pan_velocity = Vec2::ZERO;
                    self.last_overscroll = Vec2::ZERO;
                    self.stretch = CanvasStretchTransform::IDENTITY;
                    return;
                };

                let omega = self
                    .config
                    .bounce_spring_omega
                    .clamp(BOUNCE_SPRING_OMEGA_MIN, BOUNCE_SPRING_OMEGA_MAX);
                let max_over = self.config.max_overscroll_px.max(1.0);
                let coeff = self.config.rubber_band_coeff;
                let reduced = self.config.reduced_motion;

                let step_momentum_axis = |pos: &mut f32,
                                          raw: &mut f32,
                                          vel: &mut f32,
                                          arrested: &mut bool,
                                          delta: f32,
                                          min_v: f32,
                                          max_v: f32| {
                    let cur_over = if *pos > max_v {
                        *pos - max_v
                    } else if *pos < min_v {
                        *pos - min_v
                    } else {
                        0.0
                    };

                    if *arrested {
                        if cur_over.abs() > 1.0e-4 {
                            // 已被临界阻尼弹簧接管：忽略继续向外的 OS 惯性尾流，杜绝弹簧与惯性逐帧互搏。
                            if delta * cur_over >= 0.0 {
                                return;
                            }
                            // 若惯性方向反转回界内，按原越界方向判定是否越回合法边界，允许自然回拉。
                            let next = *pos + delta;
                            let returned = if cur_over > 0.0 {
                                next <= max_v
                            } else {
                                next >= min_v
                            };
                            if returned {
                                *pos = next.clamp(min_v, max_v);
                                *raw = *pos;
                                *vel = 0.0;
                                *arrested = false;
                            } else {
                                *pos = next;
                                *raw = *pos;
                            }
                        } else {
                            // 弹簧已回弹贴边：继续忽略同侧向外的剩余惯性尾流，避免二次反弹。
                            let pushing_out = (*pos >= max_v - 1.0e-3 && delta > 0.0)
                                || (*pos <= min_v + 1.0e-3 && delta < 0.0);
                            if pushing_out {
                                *vel = 0.0;
                                return;
                            }
                            if delta.abs() > 1.0e-6 {
                                *arrested = false;
                                *pos = (*pos + delta).clamp(min_v, max_v);
                                *raw = *pos;
                                *vel = 0.0;
                            }
                        }
                        return;
                    }

                    // 尚未被边界接管：
                    let next = *pos + delta;
                    if cur_over.abs() <= 1.0e-4 && next >= min_v && next <= max_v {
                        // 界内惯性严格 1:1 透传。
                        *pos = next;
                        *raw = next;
                        *vel = 0.0;
                        return;
                    }

                    if cur_over.abs() > 1.0e-4 && delta * cur_over > 0.0 {
                        // 抬手时已处于越界状态且 OS 惯性继续向外推：立即锁止惯性并把控制权交给回弹弹簧。
                        *arrested = true;
                        *raw = *pos;
                        *vel = Self::cap_outward_velocity(cur_over, *vel, max_over, omega);
                        return;
                    }

                    if cur_over.abs() <= 1.0e-4 && (next > max_v || next < min_v) {
                        // 惯性首次撞击边界：立即接管该轴，施加温和入弯阻尼与余量限幅初速后交由弹簧平滑缓冲并回弹。
                        *arrested = true;
                        if reduced {
                            *pos = next.clamp(min_v, max_v);
                            *raw = *pos;
                            *vel = 0.0;
                            return;
                        }
                        let edge = if next > max_v { max_v } else { min_v };
                        let over_raw = next - edge;
                        *pos = Self::map_asymptotic_axis(
                            edge + over_raw * 0.35,
                            min_v,
                            max_v,
                            coeff,
                            max_over,
                        );
                        *raw = *pos;
                        let entry_over = *pos - edge;
                        let raw_vel = if dt > 1.0e-4 { (delta / dt) * 0.35 } else { 0.0 };
                        let headroom_cap = (max_over - entry_over.abs()).max(0.0) * omega * 0.65;
                        *vel = raw_vel.clamp(-headroom_cap, headroom_cap);
                        return;
                    }

                    // 已越界但增量指向界内或为零。
                    if delta.abs() > 1.0e-6 {
                        let moved = *pos + delta;
                        *pos = if (cur_over > 0.0 && moved < max_v)
                            || (cur_over < 0.0 && moved > min_v)
                        {
                            moved.clamp(min_v, max_v)
                        } else {
                            moved
                        };
                        *raw = *pos;
                        *vel = 0.0;
                    }
                };

                step_momentum_axis(
                    &mut self.render_pan.x,
                    &mut self.raw_pan.x,
                    &mut self.pan_velocity.x,
                    &mut self.os_momentum_arrested[0],
                    delta_px.x,
                    min_b.x,
                    max_b.x,
                );
                step_momentum_axis(
                    &mut self.render_pan.y,
                    &mut self.raw_pan.y,
                    &mut self.pan_velocity.y,
                    &mut self.os_momentum_arrested[1],
                    delta_px.y,
                    min_b.y,
                    max_b.y,
                );

                let over = self.render_pan - clamp_pan(self.render_pan, Some((min_b, max_b)));
                self.last_overscroll = over;
                self.update_stretch_from_overscroll(over, viewport_size);
            }
            ScrollPhase::Discrete => {
                // 离散滚动（无 Started 阶段的默认分支）：即刻 1:1 跟进，不注入惯性速度尾巴。
                self.gesture_active = false;
                self.os_momentum_active = false;
                self.os_momentum_arrested = [false; 2];
                if delta_px.length_squared() > 1.0e-8 {
                    self.suppress_bounce_until_pan = false;
                }
                self.raw_pan += delta_px;
                self.update_render_pan_and_stretch(viewport_size, bounds);
                self.raw_pan = self.render_pan;
                self.pan_velocity = Vec2::ZERO;
            }
        }
    }

    /// Frames `world_rect` inside `viewport_size` with `padding_px` logical margin (`F` shortcut).
    /// Returns `false` if `viewport_size` or `world_rect` is invalid/degenerate.
    pub fn focus_world_rect(&mut self, world_rect: Rect, viewport_size: Vec2, padding_px: f32) -> bool {
        if !vec2_is_finite(viewport_size)
            || viewport_size.x <= 1.0
            || viewport_size.y <= 1.0
            || !vec2_is_finite(world_rect.min)
            || !vec2_is_finite(world_rect.max)
        {
            return false;
        }
        let pad = if padding_px.is_finite() {
            padding_px.max(0.0)
        } else {
            0.0
        };
        let avail_w = (viewport_size.x - pad * 2.0).max(1.0).min(viewport_size.x);
        let avail_h = (viewport_size.y - pad * 2.0).max(1.0).min(viewport_size.y);
        let content_size = world_rect.size();
        let zoom_x = if content_size.x > 1.0 {
            avail_w / content_size.x
        } else {
            1.0
        };
        let zoom_y = if content_size.y > 1.0 {
            avail_h / content_size.y
        } else {
            1.0
        };
        let min_z = self.config.min_zoom.max(1.0e-4);
        let max_z = self.config.max_zoom.max(min_z);
        let soft_max_z = max_z.min(1.5).max(min_z);
        let target_zoom = zoom_x.min(zoom_y).clamp(min_z, soft_max_z);
        let world_center = world_rect.min + content_size * 0.5;
        let next_pan = viewport_size * 0.5 - world_center * target_zoom;
        if !vec2_is_finite(next_pan) {
            return false;
        }
        self.zoom = target_zoom;
        self.raw_pan = next_pan;
        self.render_pan = next_pan;
        self.pan_velocity = Vec2::ZERO;
        self.gesture_active = false;
        self.os_momentum_active = false;
        self.os_momentum_arrested = [false; 2];
        self.suppress_bounce_until_pan = false;
        self.last_overscroll = Vec2::ZERO;
        self.stretch = CanvasStretchTransform::IDENTITY;
        true
    }

    /// Zooms smoothly around a focal point in viewport-local logical pixels.
    pub fn zoom_around(&mut self, factor: f32, anchor_screen: Vec2) {
        if !factor.is_finite() || factor <= 0.0 || !vec2_is_finite(anchor_screen) {
            return;
        }
        let min_z = self.config.min_zoom.max(1.0e-4);
        let max_z = self.config.max_zoom.max(min_z);
        let world_before = self.screen_to_world(anchor_screen);
        let next_zoom = (self.zoom * factor).clamp(min_z, max_z);
        if (next_zoom - self.zoom).abs() <= 1.0e-6 {
            return;
        }
        let next_pan = anchor_screen - world_before * next_zoom;
        if !vec2_is_finite(next_pan) {
            return;
        }
        self.zoom = next_zoom;
        self.raw_pan = next_pan;
        self.render_pan = next_pan;
        self.pan_velocity = Vec2::ZERO;
        self.os_momentum_active = false;
        self.os_momentum_arrested = [false; 2];
        self.last_overscroll = Vec2::ZERO;
        self.stretch = CanvasStretchTransform::IDENTITY;
        self.suppress_bounce_until_pan = true;
    }

    /// Computes Edge Auto-Pan velocity & shifts camera when dragging a node near viewport borders.
    /// Returns the world-space delta applied to the camera (so dragged node stays under pointer).
    pub fn step_edge_auto_pan(
        &mut self,
        pointer_screen: Vec2,
        viewport_size: Vec2,
        dt: f32,
        bounds: Option<(Vec2, Vec2)>,
    ) -> Vec2 {
        if !dt.is_finite() || !vec2_is_finite(viewport_size) || !vec2_is_finite(pointer_screen) {
            return Vec2::ZERO;
        }
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 || viewport_size.x <= 1.0 || viewport_size.y <= 1.0 {
            return Vec2::ZERO;
        }
        let margin = self.config.edge_auto_pan_margin_px.max(1.0);
        let max_speed = self.config.edge_auto_pan_max_speed_px;
        let axis_speed = |coord: f32, extent: f32| -> f32 {
            if coord < margin {
                let t = ((margin - coord) / margin).clamp(0.0, 1.0);
                t * t * max_speed
            } else if coord > extent - margin {
                let t = ((coord - (extent - margin)) / margin).clamp(0.0, 1.0);
                -t * t * max_speed
            } else {
                0.0
            }
        };
        let speed = Vec2::new(
            axis_speed(pointer_screen.x, viewport_size.x),
            axis_speed(pointer_screen.y, viewport_size.y),
        );
        if speed.length_squared() <= 1.0e-4 {
            return Vec2::ZERO;
        }
        let delta_px = speed * dt;
        let prev = self.render_pan;
        self.raw_pan += delta_px;
        if let Some(b) = bounds {
            self.raw_pan = clamp_pan(self.raw_pan, Some(b));
        }
        self.render_pan = self.raw_pan;
        self.stretch = CanvasStretchTransform::IDENTITY;
        let applied_px = self.render_pan - prev;
        -applied_px / self.zoom.max(1.0e-4)
    }

    /// 推进边缘越界回弹（解析解临界阻尼弹簧，`dampingRatio = 1.0`，`omega ∈ [16.0, 20.0]`）：
    /// - 未越界轴直接锁定目标并清零速度与微拉伸，绝不携带旧速度产生界内漂移；
    /// - 越界轴在步进前按剩余余量限幅向外速度，并硬钳位在 `max_overscroll_px` 内；
    /// - 越界轴收敛至 `< 0.5px` 且 `< 2.0px/s` 或触达边界（防跨 0 过冲翻边）时归零停帧；
    /// - 返回 `true` 表示仍在回弹中；返回 `false` 表示已完全静止。
    pub fn step_bounce_back(
        &mut self,
        dt: f32,
        viewport_size: Vec2,
        bounds: Option<(Vec2, Vec2)>,
    ) -> bool {
        if self.gesture_active || self.suppress_bounce_until_pan {
            return false;
        }
        let Some((min_b, max_b)) = bounds else {
            self.pan_velocity = Vec2::ZERO;
            self.os_momentum_active = false;
            self.os_momentum_arrested = [false; 2];
            self.last_overscroll = Vec2::ZERO;
            self.stretch = CanvasStretchTransform::IDENTITY;
            return false;
        };

        let target = clamp_pan(self.render_pan, Some((min_b, max_b)));
        let over_before = self.render_pan - target;
        let x_overscrolled = over_before.x.abs() > 1.0e-4;
        let y_overscrolled = over_before.y.abs() > 1.0e-4;

        // 未越界轴直接锁定目标并归零速度，避免携带旧速度触发伪弹簧漂移。
        if !x_overscrolled {
            self.render_pan.x = target.x;
            self.raw_pan.x = target.x;
            self.pan_velocity.x = 0.0;
        }
        if !y_overscrolled {
            self.render_pan.y = target.y;
            self.raw_pan.y = target.y;
            self.pan_velocity.y = 0.0;
        }
        if !x_overscrolled && !y_overscrolled {
            if !self.os_momentum_arrested[0] && !self.os_momentum_arrested[1] {
                self.os_momentum_active = false;
            }
            self.last_overscroll = Vec2::ZERO;
            self.stretch = CanvasStretchTransform::IDENTITY;
            return false;
        }
        if self.config.reduced_motion {
            self.render_pan = target;
            self.raw_pan = target;
            self.pan_velocity = Vec2::ZERO;
            self.last_overscroll = Vec2::ZERO;
            self.stretch = CanvasStretchTransform::IDENTITY;
            return false;
        }

        if !dt.is_finite() || !vec2_is_finite(viewport_size) {
            return false;
        }
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 {
            self.last_overscroll = over_before;
            self.update_stretch_from_overscroll(over_before, viewport_size);
            return true;
        }

        let omega = self
            .config
            .bounce_spring_omega
            .clamp(BOUNCE_SPRING_OMEGA_MIN, BOUNCE_SPRING_OMEGA_MAX);
        let max_over = self.config.max_overscroll_px.max(1.0);

        let step_axis = |pos: &mut f32, vel: &mut f32, axis_target: f32, over0: f32| -> bool {
            if over0.abs() <= 1.0e-4 {
                *pos = axis_target;
                *vel = 0.0;
                return false;
            }
            *vel = Self::cap_outward_velocity(over0, *vel, max_over, omega);
            let moved = step_critically_damped_axis_with_thresholds(
                pos,
                vel,
                axis_target,
                omega,
                CAMERA_BOUNCE_STOP_PX,
                CAMERA_BOUNCE_STOP_VEL,
                dt,
            );
            let mut next_over = *pos - axis_target;
            // 硬保护：任何帧都绝不允许冲破 max_overscroll_px。
            if next_over.abs() > max_over {
                next_over = next_over.signum() * max_over;
                *pos = axis_target + next_over;
                if *vel * next_over > 0.0 {
                    *vel = 0.0;
                }
            }
            // 禁止跨 0 过冲进入反向侧，既消除越界反向回弹又杜绝 stretch.pivot 瞬时翻边。
            if next_over * over0 <= 0.0
                || (next_over.abs() <= CAMERA_BOUNCE_STOP_PX && vel.abs() <= CAMERA_BOUNCE_STOP_VEL)
            {
                *pos = axis_target;
                *vel = 0.0;
                return false;
            }
            moved
        };

        let active_x = step_axis(
            &mut self.render_pan.x,
            &mut self.pan_velocity.x,
            target.x,
            over_before.x,
        );
        let active_y = step_axis(
            &mut self.render_pan.y,
            &mut self.pan_velocity.y,
            target.y,
            over_before.y,
        );
        self.raw_pan = self.render_pan;

        let cur_over = self.render_pan - target;
        self.last_overscroll = cur_over;
        if !active_x && !active_y {
            self.render_pan = target;
            self.raw_pan = target;
            self.pan_velocity = Vec2::ZERO;
            if !self.os_momentum_arrested[0] && !self.os_momentum_arrested[1] {
                self.os_momentum_active = false;
            }
            self.last_overscroll = Vec2::ZERO;
            self.stretch = CanvasStretchTransform::IDENTITY;
            return false;
        }

        // 与拖拽共用同一 `self.config.micro_stretch_max` 及连续 pivot 保护逻辑。
        self.update_stretch_from_overscroll(cur_over, viewport_size);
        true
    }

    /// Exports the current camera state as a 48B GPU [`GraphCameraUniform`].
    pub fn to_gpu_uniform(&self, viewport_size: Vec2, dpr: f32) -> GraphCameraUniform {
        let origin = self.view_origin_world();
        GraphCameraUniform {
            viewport: [
                viewport_size.x.max(1.0),
                viewport_size.y.max(1.0),
                dpr.max(1.0),
                self.zoom.max(1.0e-4),
            ],
            pan_origin: [
                origin.x,
                origin.y,
                self.stretch.pivot.x,
                self.stretch.pivot.y,
            ],
            // Scene-layer shaders render unwarped; nonlinear pixel stretch runs in the fullscreen post-pass.
            stretch_flags: [1.0, 1.0, 0.0, 0.0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rubber_band_separates_raw_and_render_pan_and_bounds_stretch() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(400.0, 300.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content));

        cam.begin_pan_drag();
        cam.apply_pan_drag(Vec2::new(1200.0, 0.0), 1.0 / 60.0, vp, bounds);
        assert!(
            cam.raw_pan.x > cam.render_pan.x,
            "render_pan must be damped"
        );
        assert!(
            cam.stretch.scale.x > 1.0
                && cam.stretch.scale.x <= 1.0 + CAMERA_MICRO_STRETCH_MAX + 1e-5,
            "micro-stretch must stay within ±1-2% range, got {}",
            cam.stretch.scale.x
        );
    }

    #[test]
    fn critically_damped_bounce_back_converges_and_stops_redraw() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(800.0, 500.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content));

        cam.begin_pan_drag();
        cam.apply_pan_drag(Vec2::new(900.0, -400.0), 1.0 / 60.0, vp, bounds);
        cam.end_pan_drag();

        let mut steps = 0;
        let mut active = true;
        while active && steps < 240 {
            active = cam.step_bounce_back(1.0 / 60.0, vp, bounds);
            steps += 1;
        }
        assert!(!active, "bounce-back must converge and stop redrawing");
        assert!(
            steps < 120,
            "should settle promptly within ~2s, took {steps} frames"
        );
        assert_eq!(cam.pan_velocity, Vec2::ZERO);
        assert!(cam.stretch.is_identity());
    }

    #[test]
    fn edge_auto_pan_activates_near_border_and_returns_world_delta() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let center_delta = cam.step_edge_auto_pan(Vec2::new(500.0, 300.0), vp, 1.0 / 60.0, None);
        assert_eq!(center_delta, Vec2::ZERO);

        let right_edge_delta =
            cam.step_edge_auto_pan(Vec2::new(990.0, 300.0), vp, 1.0 / 60.0, None);
        assert!(
            right_edge_delta.x > 0.0,
            "dragging near right edge pans world right"
        );
    }

    #[test]
    fn rubber_band_boundary_slope_is_strictly_between_zero_and_one() {
        // 校验 iOS 双曲公式在任意 max_overscroll_px 下，边界处初始斜率严格等于 c ∈ (0, 1)，绝不 > 1。
        let min_b = -200.0_f32;
        let max_b = 200.0_f32;
        let eps = 1.0e-3_f32;
        for &d in &[40.0_f32, 96.0, 140.0, 260.0] {
            let c = CAMERA_RUBBER_BAND_COEFF;
            // 界内严格 1:1
            assert_eq!(
                GraphCamera::map_asymptotic_axis(0.0, min_b, max_b, c, d),
                0.0
            );
            assert_eq!(
                GraphCamera::map_asymptotic_axis(199.5, min_b, max_b, c, d),
                199.5
            );
            // 正向越界边界初始斜率
            let y_hi = GraphCamera::map_asymptotic_axis(max_b + eps, min_b, max_b, c, d);
            let slope_hi = (y_hi - max_b) / eps;
            assert!(
                (slope_hi - c).abs() < 1.0e-3 && slope_hi > 0.0 && slope_hi < 1.0,
                "正向边界斜率必须等于 c={c} 且严格 ∈ (0,1)，实得 {slope_hi} (d={d})"
            );
            // 负向越界边界初始斜率
            let y_lo = GraphCamera::map_asymptotic_axis(min_b - eps, min_b, max_b, c, d);
            let slope_lo = (min_b - y_lo) / eps;
            assert!(
                (slope_lo - c).abs() < 1.0e-3 && slope_lo > 0.0 && slope_lo < 1.0,
                "负向边界斜率必须等于 c={c} 且严格 ∈ (0,1)，实得 {slope_lo} (d={d})"
            );
            // 全程单调且不超过渐近上限 d，局部切线斜率严格递减且 < 1
            let mut prev = max_b;
            for step in 1..=200 {
                let raw = max_b + step as f32 * 5.0;
                let cur = GraphCamera::map_asymptotic_axis(raw, min_b, max_b, c, d);
                let secant = (cur - prev) / 5.0;
                assert!(
                    secant > 0.0 && secant < 1.0,
                    "越界区间局部斜率严禁 >= 1，实得 {secant}"
                );
                assert!(cur - max_b < d, "越界渲染偏移必须严格小于渐近上限 d={d}");
                prev = cur;
            }
        }
    }

    #[test]
    fn in_bounds_mouse_drag_is_one_to_one_with_zero_drift_on_release() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        // 大内容包围盒，确保 (0,0) 附近有宽裕合法拖动范围
        let content = Rect::from_min_max(Vec2::new(-500.0, -500.0), Vec2::new(2000.0, 1500.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content));

        cam.begin_pan_drag();
        let total_delta = Vec2::new(42.5, -27.25);
        cam.apply_pan_drag(Vec2::new(20.0, -10.0), 1.0 / 60.0, vp, bounds);
        cam.apply_pan_drag(Vec2::new(22.5, -17.25), 1.0 / 60.0, vp, bounds);
        assert_eq!(cam.raw_pan, total_delta, "界内 raw_pan 必须严格 1:1 累加");
        assert_eq!(
            cam.render_pan, total_delta,
            "界内 render_pan 必须与鼠标位移严格 1:1，零 lerp"
        );
        assert_eq!(cam.pan_velocity, Vec2::ZERO, "界内拖动不得残余越界速度");
        assert!(cam.stretch.is_identity(), "界内拖动微拉伸必须保持恒等");

        // 界内松手：清零速度，且多帧 step_bounce_back 零漂移、不重绘
        cam.end_pan_drag();
        assert_eq!(cam.pan_velocity, Vec2::ZERO);
        for _ in 0..30 {
            let animating = cam.step_bounce_back(1.0 / 60.0, vp, bounds);
            assert!(!animating, "界内松手绝不能触发弹簧动画");
            assert_eq!(cam.render_pan, total_delta, "界内松手后必须零漂移");
            assert_eq!(cam.pan_velocity, Vec2::ZERO);
        }

        // 即使外部注入残留旧速度，只要当前处于合法包围盒内，step_bounce_back 仍必须锁死零漂移
        cam.pan_velocity = Vec2::new(800.0, -600.0);
        assert!(!cam.step_bounce_back(1.0 / 60.0, vp, bounds));
        assert_eq!(cam.render_pan, total_delta);
        assert_eq!(cam.pan_velocity, Vec2::ZERO);
    }

    #[test]
    fn single_axis_overscroll_locks_other_axis_shares_stretch_max_and_no_pivot_flip() {
        let mut cfg = GraphCameraConfig::default();
        cfg.micro_stretch_max = 0.42; // 自定义幅度，检验拖拽与回弹共用 config.micro_stretch_max
        let mut cam = GraphCamera::new(cfg);
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(1600.0, 1200.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content)).unwrap();

        // 仅在 X 轴拉过上界，Y 轴保持在合法范围内
        let y_in_bounds = (bounds.0.y + bounds.1.y) * 0.5;
        cam.raw_pan = Vec2::new(bounds.1.x, y_in_bounds);
        cam.render_pan = cam.raw_pan;
        cam.begin_pan_drag();
        cam.apply_pan_drag(Vec2::new(400.0, 15.0), 1.0 / 60.0, vp, Some(bounds));
        let y_expected = y_in_bounds + 15.0;
        assert_eq!(cam.render_pan.y, y_expected, "未越界 Y 轴必须 1:1 跟手");
        assert_eq!(cam.pan_velocity.y, 0.0, "未越界 Y 轴速度必须归零");
        assert!((cam.stretch.scale.y - 1.0).abs() < 1.0e-6);
        // X 轴幅度应反映自定义 0.42（大于默认 0.24）
        assert!(
            cam.stretch.scale.x > 1.0 + CAMERA_MICRO_STRETCH_MAX,
            "拖拽应使用 config.micro_stretch_max=0.42，实得 {}",
            cam.stretch.scale.x
        );
        assert_eq!(cam.stretch.pivot.x, 0.0);

        cam.end_pan_drag();
        // 人为给未越界 Y 轴注入速度，验证 step_bounce_back 直接锁死 Y 并清零
        cam.pan_velocity.y = -500.0;
        // 给 X 轴施加较大回拉速度以验证不会跨 0 反向翻边
        cam.pan_velocity.x = -2400.0;

        let mut prev_scale_x = cam.stretch.scale.x;
        let mut active = true;
        let mut steps = 0;
        while active && steps < 180 {
            active = cam.step_bounce_back(1.0 / 60.0, vp, Some(bounds));
            assert_eq!(cam.render_pan.y, y_expected, "未越界 Y 轴回弹期间严禁漂移");
            assert_eq!(cam.pan_velocity.y, 0.0);
            assert!((cam.stretch.scale.y - 1.0).abs() < 1.0e-6);
            // X 轴 pivot 绝不能在正向越界回弹过程中翻边至 vp.x
            assert_eq!(
                cam.stretch.pivot.x, 0.0,
                "正向越界回弹期间 X 轴 pivot 禁止跨 0 翻边"
            );
            assert!(
                cam.stretch.scale.x <= prev_scale_x + 1.0e-4,
                "回弹与拖拽共用 micro_stretch_max，拉伸不得突增"
            );
            prev_scale_x = cam.stretch.scale.x;
            steps += 1;
        }
        assert!(!active);
        assert_eq!(cam.render_pan.x, bounds.1.x);
        assert_eq!(cam.render_pan.y, y_expected);
        assert!(cam.stretch.is_identity());
    }

    #[test]
    fn discrete_scroll_in_bounds_produces_zero_velocity_and_zero_drift() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(-400.0, -400.0), Vec2::new(1600.0, 1200.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content));

        cam.handle_scroll(
            Vec2::new(-32.0, 18.0),
            ScrollPhase::Discrete,
            1.0 / 60.0,
            vp,
            bounds,
        );
        assert_eq!(cam.render_pan, Vec2::new(-32.0, 18.0));
        assert_eq!(cam.pan_velocity, Vec2::ZERO);
        assert!(!cam.os_momentum_active);
        assert!(!cam.step_bounce_back(1.0 / 60.0, vp, bounds));
        assert_eq!(cam.render_pan, Vec2::new(-32.0, 18.0));
    }

    #[test]
    fn fast_swipe_momentum_never_exceeds_max_overscroll_and_bounces_without_oscillation() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(1600.0, 1200.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content)).unwrap();
        let max_over = cam.config.max_overscroll_px;

        // 起点靠近右边界内侧，模拟高速向右甩手产生 60 帧连续 OS 惯性尾流
        cam.raw_pan = Vec2::new(bounds.1.x - 40.0, (bounds.0.y + bounds.1.y) * 0.5);
        cam.render_pan = cam.raw_pan;

        let mut max_seen_over = 0.0_f32;
        let mut prev_over = 0.0_f32;
        let mut returning = false;
        let mut settled_at_edge = false;

        for frame in 0..90 {
            let dt = 1.0 / 120.0;
            // 前 60 帧持续收到衰减的 OS 惯性增量（模拟 macOS ~0.5s 惯性尾流）
            if frame < 60 {
                let speed = 110.0 * (0.94_f32).powi(frame);
                cam.handle_scroll(Vec2::new(speed, 0.0), ScrollPhase::Momentum, dt, vp, Some(bounds));
            } else if frame == 60 {
                cam.handle_scroll(Vec2::ZERO, ScrollPhase::Ended, dt, vp, Some(bounds));
            }
            let _ = cam.step_bounce_back(dt, vp, Some(bounds));

            let over = cam.render_pan.x - bounds.1.x;
            assert!(
                over <= max_over + 1.0e-3,
                "第 {frame} 帧越界 {over} 超过了 max_overscroll_px={max_over}"
            );
            assert!(
                over >= -40.0 - 1.0e-3,
                "回弹不得反向穿出界内: frame={frame}, over={over}"
            );
            max_seen_over = max_seen_over.max(over);

            if frame > 0 && over > 0.0 && prev_over > 0.0 {
                if returning {
                    assert!(
                        over <= prev_over + 1.0e-3,
                        "回弹阶段严禁与 OS 惯性互搏抖动: frame={frame}, prev={prev_over}, cur={over}"
                    );
                } else if over < prev_over - 1.0e-3 {
                    returning = true;
                }
            }
            if returning && over <= 1.0e-4 {
                settled_at_edge = true;
            }
            if settled_at_edge {
                assert!(
                    over <= 1.0e-3,
                    "贴边收敛后在剩余 OS 惯性尾流期间严禁二次反弹: frame={frame}, over={over}"
                );
            }
            prev_over = over;
        }
        assert!(max_seen_over > 1.0, "高速惯性撞边应产生温和缓冲越界");
        assert!(
            (cam.render_pan.x - bounds.1.x).abs() <= CAMERA_BOUNCE_STOP_PX,
            "最终必须平稳收敛回边界，实得 {}",
            cam.render_pan.x - bounds.1.x
        );
    }

    #[test]
    fn extreme_drag_release_velocity_never_exceeds_max_overscroll() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(1200.0, 800.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content)).unwrap();
        let max_over = cam.config.max_overscroll_px;

        cam.raw_pan = Vec2::new(bounds.1.x, (bounds.0.y + bounds.1.y) * 0.5);
        cam.render_pan = cam.raw_pan;
        cam.begin_pan_drag();
        cam.apply_pan_drag(Vec2::new(240.0, 0.0), 1.0 / 240.0, vp, Some(bounds));
        cam.end_pan_drag();
        // 即使强行注入 12,000 px/s 的极端向外速度，step_bounce_back 也绝不能突破 max_overscroll_px
        cam.pan_velocity.x = 12_000.0;

        let mut active = true;
        let mut steps = 0;
        while active && steps < 240 {
            active = cam.step_bounce_back(1.0 / 120.0, vp, Some(bounds));
            let over = cam.render_pan.x - bounds.1.x;
            assert!(
                over >= -1.0e-3 && over <= max_over + 1.0e-3,
                "极端初速回弹越界 {over} 必须严格留在 [0, {max_over}]"
            );
            steps += 1;
        }
        assert!(!active);
        assert_eq!(cam.render_pan.x, bounds.1.x);
    }

    #[test]
    fn reduced_motion_fast_swipe_momentum_clamps_without_overscroll() {
        let mut cfg = GraphCameraConfig::default();
        cfg.reduced_motion = true;
        let mut cam = GraphCamera::new(cfg);
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(1600.0, 1200.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content)).unwrap();

        cam.raw_pan = Vec2::new(bounds.1.x - 10.0, (bounds.0.y + bounds.1.y) * 0.5);
        cam.render_pan = cam.raw_pan;
        for _ in 0..10 {
            cam.handle_scroll(Vec2::new(90.0, 0.0), ScrollPhase::Momentum, 1.0 / 60.0, vp, Some(bounds));
            let animating = cam.step_bounce_back(1.0 / 60.0, vp, Some(bounds));
            assert!(!animating);
            assert_eq!(cam.render_pan.x, bounds.1.x);
        }
    }

    #[test]
    fn nonlinear_elastic_stretch_peaks_near_boundary_decays_far_and_roundtrips() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(1200.0, 800.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content)).unwrap();

        cam.raw_pan = Vec2::new(bounds.1.x, (bounds.0.y + bounds.1.y) * 0.5);
        cam.render_pan = cam.raw_pan;
        cam.begin_pan_drag();
        cam.apply_pan_drag(Vec2::new(500.0, 0.0), 1.0 / 60.0, vp, Some(bounds));

        assert!(cam.stretch.pull.x > 0.05, "left-edge overscroll must produce positive pull.x");
        assert_eq!(cam.stretch.pull.y, 0.0);

        // Verify local stretch near pulled left edge (u ~ 0.05) is much stronger than far edge (u ~ 0.90).
        let near_a = cam.world_to_screen(cam.screen_to_world(Vec2::new(40.0, 300.0)));
        let near_src_0 = Vec2::new(40.0, 300.0);
        let near_src_1 = Vec2::new(60.0, 300.0);
        let far_src_0 = Vec2::new(880.0, 300.0);
        let far_src_1 = Vec2::new(900.0, 300.0);
        let near_out_dx = elastic_forward_uv(Vec2::new(near_src_1.x / vp.x, 0.5), cam.stretch.pull).x * vp.x
            - elastic_forward_uv(Vec2::new(near_src_0.x / vp.x, 0.5), cam.stretch.pull).x * vp.x;
        let far_out_dx = elastic_forward_uv(Vec2::new(far_src_1.x / vp.x, 0.5), cam.stretch.pull).x * vp.x
            - elastic_forward_uv(Vec2::new(far_src_0.x / vp.x, 0.5), cam.stretch.pull).x * vp.x;
        assert!((near_a.x - 40.0).abs() < 1.0e-2);
        assert!(
            near_out_dx > far_out_dx + 1.5,
            "near-edge stretch ({near_out_dx:.2}px) must significantly exceed far-edge ({far_out_dx:.2}px)"
        );

        // Verify borders remain sealed (no black gaps at u=0, u=1, v=0, v=1).
        let left_edge = elastic_inverse_uv(Vec2::new(0.0, 0.5), cam.stretch.pull);
        let top_edge = elastic_inverse_uv(Vec2::new(0.25, 0.0), cam.stretch.pull);
        let bottom_edge = elastic_inverse_uv(Vec2::new(0.25, 1.0), cam.stretch.pull);
        assert!(left_edge.x.abs() < 1.0e-5, "pulled left edge must stay sealed at u=0");
        assert!(top_edge.y.abs() < 1.0e-5, "top border must stay sealed at v=0");
        assert!((bottom_edge.y - 1.0).abs() < 1.0e-5, "bottom border must stay sealed at v=1");

        // Verify world_to_screen / screen_to_world round-trip accuracy across the viewport.
        for &sx in &[25.0_f32, 180.0, 500.0, 820.0, 960.0] {
            for &sy in &[30.0_f32, 180.0, 300.0, 540.0] {
                let screen = Vec2::new(sx, sy);
                let world = cam.screen_to_world(screen);
                let back = cam.world_to_screen(world);
                assert!(
                    (back - screen).length() < 0.05,
                    "roundtrip mismatch at {screen:?}: got {back:?}"
                );
            }
        }
    }

    #[test]
    fn zoom_around_preserves_anchor_and_never_triggers_bounce_back() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(1600.0, 1200.0));
        cam.zoom = 2.0;
        let bounds = cam.compute_pan_bounds(vp, Some(content)).unwrap();
        cam.raw_pan = bounds.1;
        cam.render_pan = bounds.1;
        let anchor = Vec2::new(120.0, 80.0);
        let world_before = cam.screen_to_world(anchor);

        for _ in 0..12 {
            cam.zoom_around(0.85, anchor);
            let new_bounds = cam.compute_pan_bounds(vp, Some(content));
            assert!(
                (cam.screen_to_world(anchor) - world_before).length() < 1.0e-3,
                "zoom must stay anchored to cursor"
            );
            assert!(
                cam.stretch.is_identity(),
                "zooming must never activate elastic stretch"
            );
            assert!(
                !cam.step_bounce_back(1.0 / 60.0, vp, new_bounds),
                "zooming must never trigger boundary bounce-back"
            );
        }

        // Subsequent pan drag past a boundary re-arms bounce-back normally.
        let cur_bounds = cam.compute_pan_bounds(vp, Some(content)).unwrap();
        cam.raw_pan = cur_bounds.1;
        cam.render_pan = cur_bounds.1;
        cam.begin_pan_drag();
        cam.apply_pan_drag(Vec2::new(160.0, 0.0), 1.0 / 60.0, vp, Some(cur_bounds));
        cam.end_pan_drag();
        assert!(
            cam.step_bounce_back(1.0 / 60.0, vp, Some(cur_bounds)),
            "subsequent pan overscroll should still bounce back normally"
        );
    }

    #[test]
    fn regrab_during_overscroll_bounce_is_continuous_without_double_damping_jump() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(1600.0, 1200.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content)).unwrap();

        cam.raw_pan = bounds.1;
        cam.render_pan = bounds.1;
        cam.begin_pan_drag();
        cam.apply_pan_drag(Vec2::new(260.0, 0.0), 1.0 / 60.0, vp, Some(bounds));
        cam.end_pan_drag();

        // 回弹若干帧后仍在越界状态，此时重新抓取并向外拖动 1px。
        assert!(cam.step_bounce_back(1.0 / 60.0, vp, Some(bounds)));
        let pan_before_regrab = cam.render_pan;
        assert!(pan_before_regrab.x > bounds.1.x + 10.0);

        cam.begin_pan_drag();
        cam.apply_pan_drag(Vec2::new(1.0, 0.0), 1.0 / 60.0, vp, Some(bounds));
        assert!(
            cam.render_pan.x >= pan_before_regrab.x - 1.0e-3
                && cam.render_pan.x <= pan_before_regrab.x + 1.0,
            "越界重抓向外拖 1px 不得出现二次阻尼回跳：before={}, after={}",
            pan_before_regrab.x,
            cam.render_pan.x
        );
    }

    #[test]
    fn arrested_momentum_reversing_back_in_bounds_clears_arrest_and_velocity() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(1600.0, 1200.0));
        let bounds = cam.compute_pan_bounds(vp, Some(content)).unwrap();

        // 模拟惯性撞破上界并被弹簧接管（arrested=true）
        cam.raw_pan = Vec2::new(bounds.1.x - 5.0, (bounds.0.y + bounds.1.y) * 0.5);
        cam.render_pan = cam.raw_pan;
        cam.handle_scroll(Vec2::new(40.0, 0.0), ScrollPhase::Momentum, 1.0 / 60.0, vp, Some(bounds));
        assert!(cam.os_momentum_arrested[0]);
        assert!(cam.render_pan.x > bounds.1.x);

        // 反向惯性一次性拉回合法区间内，必须解除接管并清零速度。
        let over = cam.render_pan.x - bounds.1.x;
        cam.handle_scroll(
            Vec2::new(-(over + 15.0), 0.0),
            ScrollPhase::Momentum,
            1.0 / 60.0,
            vp,
            Some(bounds),
        );
        assert!(
            !cam.os_momentum_arrested[0],
            "反向惯性回到合法区间后必须解除 arrested 状态"
        );
        assert_eq!(cam.pan_velocity.x, 0.0);
        assert!(cam.render_pan.x <= bounds.1.x && cam.render_pan.x >= bounds.0.x);
    }

    #[test]
    fn focus_world_rect_high_min_zoom_and_nan_inputs_never_panic_or_poison() {
        let mut cfg = GraphCameraConfig::default();
        cfg.min_zoom = 2.0;
        cfg.max_zoom = 4.0;
        let mut cam = GraphCamera::new(cfg);
        let vp = Vec2::new(1000.0, 600.0);
        let rect = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(400.0, 300.0));
        assert!(cam.focus_world_rect(rect, vp, 40.0));
        assert!(cam.zoom >= 2.0 && cam.zoom <= 4.0);

        // 非有限输入不能污染状态
        let snap_pan = cam.render_pan;
        let snap_zoom = cam.zoom;
        cam.zoom_around(1.2, Vec2::new(f32::NAN, 100.0));
        cam.apply_pan_drag(Vec2::new(f32::INFINITY, 0.0), 1.0 / 60.0, vp, None);
        assert!(!cam.focus_world_rect(rect, Vec2::new(f32::NAN, 600.0), 40.0));
        assert_eq!(cam.render_pan, snap_pan);
        assert_eq!(cam.zoom, snap_zoom);
        assert!(vec2_is_finite(cam.render_pan));
    }

    #[test]
    fn visible_world_rect_covers_all_four_corners_under_2d_elastic_stretch() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(1920.0, 1080.0);
        cam.stretch = CanvasStretchTransform {
            pivot: Vec2::ZERO,
            scale: Vec2::new(1.24, 1.24),
            pull: Vec2::new(0.24, 0.24),
            viewport_size: vp,
        };
        let vis = cam.visible_world_rect(vp, 0.0);
        for corner in [
            Vec2::ZERO,
            Vec2::new(vp.x, 0.0),
            Vec2::new(0.0, vp.y),
            vp,
        ] {
            let w = cam.screen_to_world(corner);
            assert!(
                w.x >= vis.min.x - 1.0e-3
                    && w.x <= vis.max.x + 1.0e-3
                    && w.y >= vis.min.y - 1.0e-3
                    && w.y <= vis.max.y + 1.0e-3,
                "4 角点 {corner:?} -> {w:?} 必须全部落入可见世界矩形 {vis:?}"
            );
        }
    }
}
