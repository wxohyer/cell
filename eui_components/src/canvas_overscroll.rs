//! UI 设计器与蓝图画布共用的边缘约束、橡皮筋惯性阻尼、临界阻尼回弹
//! 与 Android 12+ 风格整画布拉伸变形（Stretch Overscroll）数学模型。

use math::{PanInertia, Rect, Vec2};

/// 内容在视口每个轴上至少保留的可见安全边缘（逻辑像素）。
pub const MIN_VISIBLE_MARGIN: f32 = 80.0;
/// 刚越界瞬间的橡皮筋初速衰减比例。
pub const RUBBER_BAND_INITIAL_SCALE: f32 = 0.55;
/// 橡皮筋非线性刚度特征距离（逻辑像素）。
pub const RUBBER_BAND_STIFFNESS: f32 = 60.0;
/// 单轴最大允许的逻辑越界量（逻辑像素）。
pub const RUBBER_BAND_MAX_OVERSCROLL: f32 = 180.0;
/// 越界回弹临界阻尼弹簧角频率（rad/s）。
pub const BOUNCE_SPRING_OMEGA: f32 = 16.0;
/// 聚焦动画临界阻尼弹簧角频率（rad/s）。
pub const FOCUS_SPRING_OMEGA: f32 = 14.0;
/// 弹簧回弹停机位置误差阈值（逻辑像素）。
pub const BOUNCE_STOP_EPSILON: f32 = 0.25;
/// 弹簧回弹停机速度阈值（逻辑像素/秒）。
pub const BOUNCE_STOP_VELOCITY: f32 = 2.0;

/// 惯性继续向外推过边界时的额外衰减倍率。
pub const INERTIA_OVERSCROLL_BRAKE_MULTIPLIER: f32 = 6.0;
/// 惯性冲出边界的最大距离阈值，超过后立即交由弹簧回弹。
pub const INERTIA_OVERSCROLL_MAX_DISTANCE: f32 = 28.0;
/// 惯性在越界段单帧有效推进下限，低于该值立即交由弹簧回弹。
pub const INERTIA_OVERSCROLL_MIN_STEP: f32 = 0.35;

/// Android 12+ 风格整画布拉伸的渐近最大拉伸比例（6.5%，满拉 180px 时约 4.3%）。
pub const STRETCH_MAX_FACTOR: f32 = 0.065;
/// 拉伸曲线的半饱和拐点距离（逻辑像素）。
pub const STRETCH_KNEE_PX: f32 = 90.0;
/// 低于此越界像素时不激活拉伸变换，保持零开销 1:1 绘制。
pub const STRETCH_EPSILON_PX: f32 = 0.25;

/// Android 12+ 风格整画布拉伸变换参数：以 `pivot` 为锚点沿 X/Y 独立缩放 `scale`。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasStretchTransform {
    pub pivot: Vec2,
    pub scale: Vec2,
}

impl CanvasStretchTransform {
    pub const IDENTITY: Self = Self {
        pivot: Vec2::ZERO,
        scale: Vec2::new(1.0, 1.0),
    };

    #[inline]
    pub fn is_identity(&self) -> bool {
        (self.scale.x - 1.0).abs() <= 1e-6 && (self.scale.y - 1.0).abs() <= 1e-6
    }

    /// 根据当前画布视口与越界量计算拉伸锚点与轴向缩放因子。
    ///
    /// - `overscroll.x > 0`（向右拉离左壁）：锚定视口左边缘 `viewport.min.x`，向右拉伸。
    /// - `overscroll.x < 0`（向左拉离右壁）：锚定视口右边缘 `viewport.max.x`，向左拉伸。
    /// - `overscroll.y > 0`（向下拉离顶壁）：锚定视口顶边缘 `viewport.min.y`，向下拉伸。
    /// - `overscroll.y < 0`（向上拉离底壁）：锚定视口底边缘 `viewport.max.y`，向上拉伸。
    pub fn from_overscroll(viewport: Rect, overscroll: Vec2) -> Self {
        let axis = |over: f32, min_edge: f32, max_edge: f32| -> (f32, f32) {
            if !over.is_finite() || over.abs() <= STRETCH_EPSILON_PX {
                return (min_edge, 1.0);
            }
            let mag = over.abs().min(RUBBER_BAND_MAX_OVERSCROLL);
            let stretch = STRETCH_MAX_FACTOR * (mag / (mag + STRETCH_KNEE_PX));
            let pivot = if over > 0.0 { min_edge } else { max_edge };
            (pivot, 1.0 + stretch)
        };
        let (px, sx) = axis(overscroll.x, viewport.min.x, viewport.max.x);
        let (py, sy) = axis(overscroll.y, viewport.min.y, viewport.max.y);
        Self {
            pivot: Vec2::new(px, py),
            scale: Vec2::new(sx, sy),
        }
    }
}

/// 将 `pan` 夹紧到给定安全区间；若无区间约束则原样返回。
#[inline]
pub fn clamp_pan(pan: Vec2, pan_bounds: Option<(Vec2, Vec2)>) -> Vec2 {
    let Some((min_pan, max_pan)) = pan_bounds else {
        return pan;
    };
    Vec2::new(
        pan.x.clamp(min_pan.x, max_pan.x),
        pan.y.clamp(min_pan.y, max_pan.y),
    )
}

/// 返回 `pan` 超出安全区间的偏移向量（区间内为 `Vec2::ZERO`）。
#[inline]
pub fn pan_overscroll(pan: Vec2, pan_bounds: Option<(Vec2, Vec2)>) -> Vec2 {
    pan - clamp_pan(pan, pan_bounds)
}

fn apply_rubber_band_axis(pos: f32, delta: f32, min_p: f32, max_p: f32) -> f32 {
    if delta == 0.0 || !delta.is_finite() {
        return pos;
    }
    let raw = pos + delta;
    // 在安全区间内完全 1:1 跟随。
    if pos >= min_p && pos <= max_p && raw >= min_p && raw <= max_p {
        return raw;
    }
    // 已在安全区外但用户正在往回拉：1:1 跟随，不施加阻力。
    if (pos > max_p && delta < 0.0) || (pos < min_p && delta > 0.0) {
        return raw;
    }
    // 从区间内跨越边界，先无阻力走到边界点，剩余位移施加非线性阻尼。
    let (boundary, sign, remaining) = if raw > max_p {
        if pos < max_p {
            (max_p, 1.0, raw - max_p)
        } else {
            (max_p, 1.0, delta)
        }
    } else if pos > min_p {
        (min_p, -1.0, raw - min_p)
    } else {
        (min_p, -1.0, delta)
    };
    let current_over = ((pos - boundary) * sign).max(0.0);
    let ratio = 1.0 + current_over / RUBBER_BAND_STIFFNESS;
    let scale = RUBBER_BAND_INITIAL_SCALE / (ratio * ratio);
    let damped = remaining * scale;
    let next_over = (current_over + damped.abs()).min(RUBBER_BAND_MAX_OVERSCROLL);
    boundary + sign * next_over
}

/// 在安全区间内 1:1 平移，越界时按非线性阻尼缓慢拉开并封顶。
pub fn apply_rubber_band_pan_delta(
    pan: Vec2,
    delta: Vec2,
    pan_bounds: Option<(Vec2, Vec2)>,
) -> Vec2 {
    let Some((min_pan, max_pan)) = pan_bounds else {
        return pan + delta;
    };
    Vec2::new(
        apply_rubber_band_axis(pan.x, delta.x, min_pan.x, max_pan.x),
        apply_rubber_band_axis(pan.y, delta.y, min_pan.y, max_pan.y),
    )
}

/// 临界阻尼弹簧单轴步进（自定义停机位置与速度阈值，无过冲收敛到 `target`）。
pub fn step_critically_damped_axis_with_thresholds(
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

/// 临界阻尼弹簧单轴步进（使用默认平移停机阈值，无过冲、自然减速收敛到 `target`）。
pub fn step_critically_damped_axis(
    pos: &mut f32,
    velocity: &mut f32,
    target: f32,
    omega: f32,
    dt: f32,
) -> bool {
    step_critically_damped_axis_with_thresholds(
        pos,
        velocity,
        target,
        omega,
        BOUNCE_STOP_EPSILON,
        BOUNCE_STOP_VELOCITY,
        dt,
    )
}

/// 推进越界橡皮筋/拉伸回弹动画，返回本帧是否产生了位移。
pub fn step_pan_bounce_back(
    pan: &mut Vec2,
    velocity: &mut Vec2,
    pan_bounds: Option<(Vec2, Vec2)>,
    dt: f32,
) -> bool {
    let dt = dt.clamp(0.0, 0.05);
    if dt <= 0.0 {
        return false;
    }
    let target = clamp_pan(*pan, pan_bounds);
    let moved_x = step_critically_damped_axis(
        &mut pan.x,
        &mut velocity.x,
        target.x,
        BOUNCE_SPRING_OMEGA,
        dt,
    );
    let moved_y = step_critically_damped_axis(
        &mut pan.y,
        &mut velocity.y,
        target.y,
        BOUNCE_SPRING_OMEGA,
        dt,
    );
    moved_x || moved_y
}

/// 统一推进惯性平移与越界刹车：
/// - 惯性继续向外推时施加 6 倍衰减刹车，让触控板/滚轮甩动平滑进入整画布拉伸；
/// - 越界超过 28px 或单帧推进低于 0.35px 时终止惯性并把衰减后的速度交接给回弹弹簧。
///
/// 返回 `(是否产生位移, 是否刚从惯性切入回弹)`。
pub fn step_pan_inertia_with_overscroll(
    pan: &mut Vec2,
    inertia: &mut PanInertia,
    bounce_velocity: &mut Vec2,
    pan_bounds: Option<(Vec2, Vec2)>,
    dt: f32,
) -> (bool, bool) {
    let dt = dt.clamp(0.0, 0.05);
    let inertia_delta = inertia.advance(dt);
    if inertia_delta == Vec2::ZERO {
        return (false, false);
    }
    let old_pan = *pan;
    *pan = apply_rubber_band_pan_delta(old_pan, inertia_delta, pan_bounds);
    let applied = *pan - old_pan;
    let moved = applied != Vec2::ZERO;
    let overscroll = pan_overscroll(*pan, pan_bounds);
    let pushing_out =
        (overscroll.x * inertia_delta.x > 0.0) || (overscroll.y * inertia_delta.y > 0.0);
    if overscroll != Vec2::ZERO && pushing_out {
        let _ = inertia.advance(dt * INERTIA_OVERSCROLL_BRAKE_MULTIPLIER);
        if overscroll.length() >= INERTIA_OVERSCROLL_MAX_DISTANCE
            || applied.length() < INERTIA_OVERSCROLL_MIN_STEP
        {
            inertia.cancel();
            if dt > 0.0 {
                if overscroll.x != 0.0 {
                    bounce_velocity.x = (applied.x / dt) * 0.2;
                }
                if overscroll.y != 0.0 {
                    bounce_velocity.y = (applied.y / dt) * 0.2;
                }
            }
            return (moved, true);
        }
    }
    (moved, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretch_transform_is_identity_within_epsilon_and_anchors_pulled_edge() {
        let viewport = Rect::from_min_max(Vec2::new(24.0, 24.0), Vec2::new(1024.0, 724.0));
        assert!(CanvasStretchTransform::from_overscroll(viewport, Vec2::ZERO).is_identity());
        assert!(
            CanvasStretchTransform::from_overscroll(viewport, Vec2::new(0.2, -0.2)).is_identity()
        );

        let right_pull = CanvasStretchTransform::from_overscroll(viewport, Vec2::new(90.0, 0.0));
        assert_eq!(right_pull.pivot.x, viewport.min.x);
        assert!((right_pull.scale.x - (1.0 + STRETCH_MAX_FACTOR * 0.5)).abs() < 1e-5);
        assert_eq!(right_pull.scale.y, 1.0);

        let left_pull = CanvasStretchTransform::from_overscroll(viewport, Vec2::new(-180.0, -90.0));
        assert_eq!(left_pull.pivot.x, viewport.max.x);
        assert_eq!(left_pull.pivot.y, viewport.max.y);
        assert!(left_pull.scale.x > 1.0 && left_pull.scale.x < 1.0 + STRETCH_MAX_FACTOR);
        assert!(left_pull.scale.y > 1.0 && left_pull.scale.y < 1.0 + STRETCH_MAX_FACTOR);
    }

    #[test]
    fn rubber_band_caps_overscroll_and_spring_bounces_back_without_oscillation() {
        let bounds = Some((Vec2::new(-200.0, -200.0), Vec2::new(200.0, 200.0)));
        let mut pan = Vec2::new(200.0, 0.0);
        for _ in 0..80 {
            pan = apply_rubber_band_pan_delta(pan, Vec2::new(40.0, 0.0), bounds);
        }
        assert!(pan.x > 200.0);
        assert!(pan.x <= 200.0 + RUBBER_BAND_MAX_OVERSCROLL + 1e-3);

        let mut vel = Vec2::ZERO;
        let mut prev_x = pan.x;
        for _ in 0..120 {
            step_pan_bounce_back(&mut pan, &mut vel, bounds, 1.0 / 60.0);
            assert!(pan.x <= prev_x + 1e-4, "spring must not oscillate outward");
            assert!(pan.x >= 200.0 - 1e-4, "critically damped spring must not overshoot");
            prev_x = pan.x;
        }
        assert_eq!(pan.x, 200.0);
        assert_eq!(vel, Vec2::ZERO);
    }
}
