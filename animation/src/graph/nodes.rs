use crate::core::Lerp;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ParamValue {
    /// 布尔参数，可用于状态切换。
    Bool(bool),
    /// 浮点参数，通常代表插值或阈值。
    F32(f32),
}

/// 示例插值节点，演示如何在图中复用 `Lerp` 能力。
pub struct LerpNode<T: Copy + Lerp> {
    pub a: T,
    pub b: T,
    pub alpha: f32,
    pub out: T,
}
impl<T: Copy + Lerp> LerpNode<T> {
    pub fn eval(&mut self) {
        self.out = T::lerp(self.a, self.b, self.alpha.clamp(0.0, 1.0));
    }
}

/// 示例相加节点，用于后续扩展更复杂的图运算。
pub struct AddNode<T: Copy + std::ops::Add<Output = T>> {
    pub a: T,
    pub b: T,
    pub out: T,
}
impl<T: Copy + std::ops::Add<Output = T>> AddNode<T> {
    pub fn eval(&mut self) {
        self.out = self.a + self.b;
    }
}
