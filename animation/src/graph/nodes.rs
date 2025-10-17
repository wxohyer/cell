use crate::core::Lerp;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ParamValue {
    Bool(bool),
    F32(f32),
}

/// Example graph nodes (placeholders)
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
