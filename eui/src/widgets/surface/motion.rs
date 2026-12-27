//! Unified Motion presets and velocity-preserving damped spring state for `Surface`.

use crate::motion::{MotionPreset, MotionTheme};

/// `Surface` 交互状态（对齐 EUI 三层 Motion Tokens）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SurfaceInteractionState {
    #[default]
    Rest,
    Hover,
    Active,
    Focus,
    Disabled,
}

impl SurfaceInteractionState {
    pub const fn targets(self) -> SurfaceMotionTargets {
        match self {
            Self::Rest => SurfaceMotionTargets {
                scale: 1.000,
                lift_px: 0.0,
                focus_alpha: 0.0,
                hover_boost: 0.00,
                opacity_mul: 1.0,
            },
            Self::Hover => SurfaceMotionTargets {
                scale: 1.022,
                lift_px: 6.5,
                focus_alpha: 0.0,
                hover_boost: 0.45,
                opacity_mul: 1.0,
            },
            Self::Active => SurfaceMotionTargets {
                scale: 0.972,
                lift_px: -5.5,
                focus_alpha: 0.0,
                hover_boost: 0.25,
                opacity_mul: 1.0,
            },
            Self::Focus => SurfaceMotionTargets {
                scale: 1.010,
                lift_px: 2.5,
                focus_alpha: 1.0,
                hover_boost: 0.35,
                opacity_mul: 1.0,
            },
            Self::Disabled => SurfaceMotionTargets {
                scale: 1.000,
                lift_px: -2.0,
                focus_alpha: 0.0,
                hover_boost: 0.00,
                opacity_mul: 0.52,
            },
        }
    }

    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::Rest => "静息 Rest",
            Self::Hover => "悬停 Hover",
            Self::Active => "按压 Active",
            Self::Focus => "焦点 Focus",
            Self::Disabled => "禁用 Disabled",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceMotionTargets {
    pub scale: f32,
    pub lift_px: f32,
    pub focus_alpha: f32,
    pub hover_boost: f32,
    pub opacity_mul: f32,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SpringParams {
    pub stiffness: f32,
    pub damping: f32,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceMotionPreset {
    pub scale_spring: SpringParams,
    pub lift_spring: SpringParams,
    pub focus_spring: SpringParams,
    pub hover_spring: SpringParams,
    pub sleep_eps_pos: f32,
    pub sleep_eps_vel: f32,
}

impl Default for SurfaceMotionPreset {
    fn default() -> Self {
        Self::tool()
    }
}

impl SurfaceMotionPreset {
    /// 利落工具风（Critically-damped / 快收稳停，约 140ms 休眠）。
    pub const fn tool() -> Self {
        Self {
            scale_spring: SpringParams {
                stiffness: 340.0,
                damping: 28.0,
            },
            lift_spring: SpringParams {
                stiffness: 320.0,
                damping: 27.0,
            },
            focus_spring: SpringParams {
                stiffness: 360.0,
                damping: 30.0,
            },
            hover_spring: SpringParams {
                stiffness: 280.0,
                damping: 26.0,
            },
            sleep_eps_pos: 0.0005,
            sleep_eps_vel: 0.0010,
        }
    }

    /// 灵动弹簧风（欠阻尼微弹性过冲，手感更灵动）。
    pub const fn expressive() -> Self {
        Self {
            scale_spring: SpringParams {
                stiffness: 360.0,
                damping: 21.0,
            },
            lift_spring: SpringParams {
                stiffness: 310.0,
                damping: 20.0,
            },
            focus_spring: SpringParams {
                stiffness: 360.0,
                damping: 28.0,
            },
            hover_spring: SpringParams {
                stiffness: 280.0,
                damping: 24.0,
            },
            sleep_eps_pos: 0.0005,
            sleep_eps_vel: 0.0010,
        }
    }

    /// 按仓库统一 `MotionPreset` 映射弹簧参数。
    pub const fn from_motion_preset(preset: MotionPreset) -> Self {
        match preset {
            MotionPreset::Tool | MotionPreset::Reduced => Self::tool(),
            MotionPreset::Expressive => Self::expressive(),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SpringValue {
    pub value: f32,
    pub velocity: f32,
}

impl SpringValue {
    pub const fn new(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
        }
    }

    /// 推进一帧；返回 `true` 表示仍在运动（需要继续请求重绘），`false` 表示已进入休眠（0% 空转）。
    pub fn step(
        &mut self,
        target: f32,
        params: SpringParams,
        dt: f32,
        reduced_motion: bool,
        eps_pos: f32,
        eps_vel: f32,
    ) -> bool {
        if reduced_motion {
            let changed = (self.value - target).abs() > eps_pos;
            self.value = target;
            self.velocity = 0.0;
            return changed;
        }
        let clamped_dt = dt.clamp(0.0, 0.05);
        let accel = (target - self.value) * params.stiffness - self.velocity * params.damping;
        self.velocity += accel * clamped_dt;
        self.value += self.velocity * clamped_dt;

        if (self.value - target).abs() < eps_pos && self.velocity.abs() < eps_vel {
            self.value = target;
            self.velocity = 0.0;
            return false;
        }
        true
    }
}

/// 聚合 `Surface` 全部弹簧通道与休眠状态。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SurfaceMotionState {
    pub scale: SpringValue,
    pub lift_px: SpringValue,
    pub focus_alpha: SpringValue,
    pub hover_boost: SpringValue,
    pub opacity_mul: SpringValue,
    pub pointer_mix: SpringValue,
    sleeping: bool,
}

impl Default for SurfaceMotionState {
    fn default() -> Self {
        Self {
            scale: SpringValue::new(1.0),
            lift_px: SpringValue::new(0.0),
            focus_alpha: SpringValue::new(0.0),
            hover_boost: SpringValue::new(0.0),
            opacity_mul: SpringValue::new(1.0),
            pointer_mix: SpringValue::new(0.0),
            sleeping: true,
        }
    }
}

impl SurfaceMotionState {
    pub fn is_sleeping(&self) -> bool {
        self.sleeping
    }

    pub fn wake(&mut self) {
        self.sleeping = false;
    }

    /// 推进所有弹簧通道并更新休眠状态；返回 `true` 表示本帧有变化或仍需继续重绘。
    pub fn step(
        &mut self,
        state: SurfaceInteractionState,
        pointer_active: bool,
        dt: f32,
        motion: MotionTheme,
    ) -> bool {
        let reduced = !motion.enabled || motion.reduced_motion || motion.preset == MotionPreset::Reduced;
        let preset = SurfaceMotionPreset::from_motion_preset(motion.preset);
        let targets = state.targets();
        let target_scale = if reduced { 1.0 } else { targets.scale };
        let target_ptr = if pointer_active && state != SurfaceInteractionState::Disabled {
            1.0
        } else {
            0.0
        };
        let scale_params = if state == SurfaceInteractionState::Active {
            SpringParams {
                stiffness: 380.0,
                damping: if motion.preset == MotionPreset::Expressive {
                    24.0
                } else {
                    30.0
                },
            }
        } else {
            preset.scale_spring
        };

        let mut active = false;
        active |= self.scale.step(
            target_scale,
            scale_params,
            dt,
            reduced,
            preset.sleep_eps_pos,
            preset.sleep_eps_vel,
        );
        active |= self.lift_px.step(
            targets.lift_px,
            preset.lift_spring,
            dt,
            reduced,
            preset.sleep_eps_pos * 20.0,
            preset.sleep_eps_vel * 20.0,
        );
        active |= self.focus_alpha.step(
            targets.focus_alpha,
            preset.focus_spring,
            dt,
            reduced,
            preset.sleep_eps_pos,
            preset.sleep_eps_vel,
        );
        active |= self.hover_boost.step(
            targets.hover_boost,
            preset.hover_spring,
            dt,
            reduced,
            preset.sleep_eps_pos,
            preset.sleep_eps_vel,
        );
        active |= self.opacity_mul.step(
            targets.opacity_mul,
            preset.hover_spring,
            dt,
            reduced,
            preset.sleep_eps_pos,
            preset.sleep_eps_vel,
        );
        active |= self.pointer_mix.step(
            target_ptr,
            preset.hover_spring,
            dt,
            reduced,
            preset.sleep_eps_pos,
            preset.sleep_eps_vel,
        );
        self.sleeping = !active;
        active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_value_converges_and_sleeps_deterministically() {
        let mut s = SpringValue::new(1.0);
        let preset = SurfaceMotionPreset::tool();
        let dt = 1.0 / 120.0;
        let mut elapsed = 0.0;
        let mut running = true;
        // Default tool spring (`k=340, c=28`) settles to production sleep thresholds
        // (`eps_pos=0.0005`, `eps_vel=0.001`) cleanly within 0.45s without jitter.
        while elapsed < 0.45 && running {
            running = s.step(
                1.022,
                preset.scale_spring,
                dt,
                false,
                preset.sleep_eps_pos,
                preset.sleep_eps_vel,
            );
            elapsed += dt;
        }
        assert!(
            !running,
            "spring should sleep within 450ms (elapsed={elapsed:.3}s, val={}, vel={})",
            s.value,
            s.velocity
        );
        assert!((s.value - 1.022).abs() < 0.001);
        assert_eq!(s.velocity, 0.0);
    }

    #[test]
    fn reduced_motion_snaps_immediately_without_scale_bounce() {
        let mut state = SurfaceMotionState::default();
        state.wake();
        let active = state.step(
            SurfaceInteractionState::Hover,
            true,
            1.0 / 60.0,
            MotionTheme::reduced(),
        );
        // Scale stays 1.0 under Reduced Motion (no bounce), lift snaps immediately.
        assert_eq!(state.scale.value, 1.0);
        assert_eq!(state.lift_px.value, 6.5);
        assert_eq!(state.scale.velocity, 0.0);
        // Next frame sleeps cleanly (0% idle redraw).
        let next = state.step(
            SurfaceInteractionState::Hover,
            true,
            1.0 / 60.0,
            MotionTheme::reduced(),
        );
        assert!(!next);
        assert!(state.is_sleeping());
        let _ = active;
    }

    #[test]
    fn expressive_preset_produces_observable_overshoot_unlike_reduced() {
        let mut state = SurfaceMotionState::default();
        let mut peak = 1.0_f32;
        for _ in 0..45 {
            state.step(
                SurfaceInteractionState::Hover,
                false,
                1.0 / 60.0,
                MotionTheme::expressive(),
            );
            peak = peak.max(state.scale.value);
        }
        assert!(
            peak > 1.022,
            "expressive spring should overshoot hover target 1.022, got {peak}"
        );
    }
}
