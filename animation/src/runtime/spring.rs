//! 轻量级零堆分配阻尼弹簧原语，用于 UI 空间位移动效的速度继承与自然折返。

/// 单步物理积分允许的最大时间步长（秒），避免切后台或卡顿恢复时数值爆炸。
pub const SPRING_MAX_DT: f32 = 0.05;

/// 弹簧休眠判据阈值：位置误差与速度绝对值均小于此值时吸附至目标并停止推进。
pub const SPRING_REST_EPSILON: f32 = 0.001;

/// 二阶阻尼弹簧参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringSpec {
    /// 刚度系数 k（越大回弹越快）。
    pub stiffness: f32,
    /// 阻尼系数 c（控制衰减速度与是否过冲）。
    pub damping: f32,
    /// 质量 m（通常取 1.0）。
    pub mass: f32,
}

impl SpringSpec {
    pub const fn new(stiffness: f32, damping: f32, mass: f32) -> Self {
        Self {
            stiffness,
            damping,
            mass,
        }
    }

    /// 返回无量纲阻尼比 $\zeta = \frac{c}{2\sqrt{km}}$；参数非法时返回 `0.0`。
    pub fn damping_ratio(self) -> f32 {
        if !self.stiffness.is_finite()
            || !self.damping.is_finite()
            || !self.mass.is_finite()
            || self.stiffness <= 0.0
            || self.mass <= 0.0
            || self.damping < 0.0
        {
            return 0.0;
        }
        self.damping / (2.0 * (self.stiffness * self.mass).sqrt())
    }
}

impl Default for SpringSpec {
    fn default() -> Self {
        Self {
            stiffness: 380.0,
            damping: 32.0,
            mass: 1.0,
        }
    }
}

/// 零堆分配阻尼弹簧运行时状态。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpringState {
    pub value: f32,
    pub velocity: f32,
}

impl SpringState {
    pub const fn new(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
        }
    }

    /// 立即吸附到指定值并清零速度。
    pub fn snap_to(&mut self, value: f32) {
        self.value = value;
        self.velocity = 0.0;
    }

    /// 判断当前状态相对 `target` 是否仍需继续推进。
    pub fn is_active(&self, target: f32) -> bool {
        if !target.is_finite() || !self.value.is_finite() || !self.velocity.is_finite() {
            return false;
        }
        (self.value - target).abs() >= SPRING_REST_EPSILON
            || self.velocity.abs() >= SPRING_REST_EPSILON
    }

    /// 按二阶阻尼谐振子解析解推进一帧，返回推进后是否仍处于活跃状态。
    ///
    /// - `reduced_motion == true` 时直接吸附至 `target`、清零速度并返回 `false`；
    /// - `dt` 会被夹取到 `[0.0, SPRING_MAX_DT]`，防止切后台或卡顿恢复时数值爆炸；
    /// - 满足休眠判据时立即吸附至 `target`、清零速度并返回 `false`，保证静止帧零空转。
    pub fn step(&mut self, target: f32, dt: f32, spec: SpringSpec, reduced_motion: bool) -> bool {
        if !target.is_finite() {
            self.velocity = 0.0;
            return false;
        }

        if reduced_motion
            || !spec.stiffness.is_finite()
            || spec.stiffness <= 0.0
            || !spec.mass.is_finite()
            || spec.mass <= 0.0
            || !spec.damping.is_finite()
            || spec.damping < 0.0
            || !self.value.is_finite()
            || !self.velocity.is_finite()
        {
            self.snap_to(target);
            return false;
        }

        if !self.is_active(target) {
            self.snap_to(target);
            return false;
        }

        if !dt.is_finite() || dt <= 0.0 {
            return true;
        }

        let dt = dt.clamp(0.0, SPRING_MAX_DT);
        let x0 = self.value - target;
        let v0 = self.velocity;
        let omega0 = (spec.stiffness / spec.mass).sqrt();
        let zeta = spec.damping / (2.0 * (spec.stiffness * spec.mass).sqrt());

        let (x, v) = if zeta < 1.0 - 1.0e-4 {
            // 欠阻尼（带微弹性过冲）
            let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
            let decay = (-zeta * omega0 * dt).exp();
            let c1 = x0;
            let c2 = (v0 + zeta * omega0 * x0) / omega_d;
            let cos_t = (omega_d * dt).cos();
            let sin_t = (omega_d * dt).sin();
            let x = decay * (c1 * cos_t + c2 * sin_t);
            let v = decay
                * ((c2 * omega_d - c1 * zeta * omega0) * cos_t
                    - (c1 * omega_d + c2 * zeta * omega0) * sin_t);
            (x, v)
        } else if zeta <= 1.0 + 1.0e-4 {
            // 临界阻尼（最快收敛且无过冲）
            let decay = (-omega0 * dt).exp();
            let c1 = x0;
            let c2 = v0 + omega0 * x0;
            let x = decay * (c1 + c2 * dt);
            let v = decay * (c2 - omega0 * (c1 + c2 * dt));
            (x, v)
        } else {
            // 过阻尼（平滑无过冲）
            let s = omega0 * (zeta * zeta - 1.0).sqrt();
            let r1 = -zeta * omega0 + s;
            let r2 = -zeta * omega0 - s;
            let c1 = (v0 - r2 * x0) / (r1 - r2);
            let c2 = x0 - c1;
            let e1 = (r1 * dt).exp();
            let e2 = (r2 * dt).exp();
            let x = c1 * e1 + c2 * e2;
            let v = c1 * r1 * e1 + c2 * r2 * e2;
            (x, v)
        };

        let next_value = target + x;
        if !next_value.is_finite() || !v.is_finite() {
            self.snap_to(target);
            return false;
        }

        self.value = next_value;
        self.velocity = v;

        if !self.is_active(target) {
            self.snap_to(target);
            false
        } else {
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_and_enters_rest_state_without_endless_oscillation() {
        let spec = SpringSpec::new(420.0, 32.0, 1.0);
        let mut spring = SpringState::new(0.0);
        assert!(spring.is_active(1.0));

        let mut steps = 0;
        let mut saw_overshoot = false;
        while spring.step(1.0, 1.0 / 60.0, spec, false) {
            if spring.value > 1.0 {
                saw_overshoot = true;
            }
            steps += 1;
            assert!(steps < 300, "spring failed to settle within 5 seconds");
        }

        assert!(saw_overshoot, "underdamped spring should exhibit subtle overshoot");
        assert_eq!(spring.value, 1.0);
        assert_eq!(spring.velocity, 0.0);
        assert!(!spring.is_active(1.0));
        // 休眠后再步进应保持静止、零空转
        assert!(!spring.step(1.0, 1.0 / 60.0, spec, false));
        assert_eq!(spring.value, 1.0);
        assert_eq!(spring.velocity, 0.0);
    }

    #[test]
    fn spring_retarget_preserves_velocity_continuously_without_jump() {
        let spec = SpringSpec::new(360.0, 30.0, 1.0);
        let mut spring = SpringState::new(0.0);

        for _ in 0..5 {
            assert!(spring.step(1.0, 1.0 / 60.0, spec, false));
        }
        let value_at_turn = spring.value;
        let velocity_at_turn = spring.velocity;
        assert!(value_at_turn > 0.0 && value_at_turn < 1.0);
        assert!(velocity_at_turn > 0.0, "should have positive forward velocity");

        // 反向折返到 0.0：首小步仍受原有正向惯性影响，不会瞬跳
        assert!(spring.step(0.0, 0.002, spec, false));
        assert!(
            spring.value > value_at_turn,
            "positive velocity should carry slightly forward before turning back"
        );
        assert!(
            (spring.value - value_at_turn).abs() < 0.05,
            "value transition across retarget must stay continuous"
        );
        assert!(
            spring.velocity < velocity_at_turn,
            "restoring force toward 0.0 should decelerate forward velocity"
        );

        // 持续步进后应稳定收敛回 0.0
        let mut steps = 0;
        while spring.step(0.0, 1.0 / 60.0, spec, false) {
            steps += 1;
            assert!(steps < 300);
        }
        assert_eq!(spring.value, 0.0);
        assert_eq!(spring.velocity, 0.0);
    }

    #[test]
    fn spring_clamps_huge_dt_and_remains_numerically_stable() {
        let spec = SpringSpec::new(420.0, 32.0, 1.0);
        let mut huge = SpringState::new(0.0);
        let mut clamped = SpringState::new(0.0);

        let active_huge = huge.step(1.0, 2.0, spec, false);
        let active_clamped = clamped.step(1.0, SPRING_MAX_DT, spec, false);

        assert_eq!(active_huge, active_clamped);
        assert_eq!(huge.value, clamped.value);
        assert_eq!(huge.velocity, clamped.velocity);
        assert!(huge.value.is_finite() && huge.value.abs() < 2.0);
        assert!(huge.velocity.is_finite());

        // 负 dt 或 NaN dt 不应破坏状态
        let snapshot = huge;
        assert!(huge.step(1.0, -0.5, spec, false));
        assert_eq!(huge, snapshot);
        assert!(huge.step(1.0, f32::NAN, spec, false));
        assert_eq!(huge, snapshot);
    }

    #[test]
    fn reduced_motion_snaps_immediately_and_returns_false() {
        let spec = SpringSpec::new(420.0, 32.0, 1.0);
        let mut spring = SpringState {
            value: 0.25,
            velocity: 4.5,
        };

        assert!(!spring.step(1.0, 1.0 / 60.0, spec, true));
        assert_eq!(spring.value, 1.0);
        assert_eq!(spring.velocity, 0.0);
        assert!(!spring.is_active(1.0));
    }

    #[test]
    fn critically_damped_and_overdamped_springs_converge_without_overshoot() {
        // 临界阻尼：k=400, m=1 => c=40 (zeta=1.0)
        let critical = SpringSpec::new(400.0, 40.0, 1.0);
        assert!((critical.damping_ratio() - 1.0).abs() < 1e-5);
        let mut s_crit = SpringState::new(0.0);
        let mut steps = 0;
        while s_crit.step(1.0, 1.0 / 60.0, critical, false) {
            assert!(s_crit.value <= 1.0 + 1e-5);
            steps += 1;
            assert!(steps < 300);
        }
        assert_eq!(s_crit.value, 1.0);

        // 过阻尼：k=400, m=1, c=60 (zeta=1.5)
        let overdamped = SpringSpec::new(400.0, 60.0, 1.0);
        assert!(overdamped.damping_ratio() > 1.4);
        let mut s_over = SpringState::new(0.0);
        let mut steps = 0;
        while s_over.step(1.0, 1.0 / 60.0, overdamped, false) {
            assert!(s_over.value <= 1.0 + 1e-5);
            steps += 1;
            assert!(steps < 400);
        }
        assert_eq!(s_over.value, 1.0);
    }
}
