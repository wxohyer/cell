use crate::core::Vec2;

#[derive(Clone, Copy, Debug, PartialEq)]
/// 圆形的几何描述。
pub struct Circle {
    /// 圆心位置。
    pub center: Vec2,
    /// 半径大小。
    pub radius: f32,
}

impl Circle {
    pub fn new(center: Vec2, radius: f32) -> Self {
        Self { center, radius }
    }
}
