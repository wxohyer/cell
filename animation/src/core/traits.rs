use math::core::Quat;
use math::{Vec2, Vec3, Vec4};

/// 可线性插值的类型需要实现该 trait，统一插值行为。
pub trait Lerp: Sized + Copy {
    fn lerp(a: Self, b: Self, t: f32) -> Self;
}

impl Lerp for f32 {
    #[inline]
    fn lerp(a: f32, b: f32, t: f32) -> f32 {
        a + (b - a) * t
    }
}
impl Lerp for Vec2 {
    #[inline]
    fn lerp(a: Vec2, b: Vec2, t: f32) -> Vec2 {
        a + (b - a) * t
    }
}
impl Lerp for Vec3 {
    #[inline]
    fn lerp(a: Vec3, b: Vec3, t: f32) -> Vec3 {
        a + (b - a) * t
    }
}
impl Lerp for Vec4 {
    #[inline]
    fn lerp(a: Vec4, b: Vec4, t: f32) -> Vec4 {
        a + (b - a) * t
    }
}

impl Lerp for Quat {
    #[inline]
    fn lerp(a: Quat, b: Quat, t: f32) -> Quat {
        a.slerp(b, t)
    }
}

/// 将归一化时间限制在 `[0,1]`，避免取样越界。
#[inline]
pub fn clamp01(x: f32) -> f32 {
    x.max(0.0).min(1.0)
}

/// 保存动画持续时间与已播放时长的辅助结构（单位：秒）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NowDuration {
    pub elapsed: f32,
    pub duration: f32,
}

impl NowDuration {
    pub fn new(duration: f32) -> Self {
        Self {
            elapsed: 0.0,
            duration,
        }
    }
    /// 当前是否已经播放结束。
    pub fn is_finished(&self) -> bool {
        self.elapsed >= self.duration
    }
    /// 返回进度比例，自动处理 0 时长的特殊情况。
    pub fn ratio(&self) -> f32 {
        if self.duration <= 0.0 {
            1.0
        } else {
            (self.elapsed / self.duration).clamp(0.0, 1.0)
        }
    }
    /// 推进内部计时。
    pub fn advance(&mut self, dt: f32) {
        self.elapsed += dt;
        if self.elapsed.is_nan() {
            self.elapsed = self.duration;
        }
    }
}
