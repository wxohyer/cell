use crate::core::Vec2;

#[derive(Clone, Copy, Debug, PartialEq)]
/// 椭圆的几何描述。
pub struct Ellipse {
    /// 椭圆的中心点。
    pub center: Vec2,
    /// 沿 X、Y 轴的半径。
    pub radii: Vec2,
}

impl Ellipse {
    pub fn new(center: Vec2, radii: Vec2) -> Self {
        Self { center, radii }
    }
}
