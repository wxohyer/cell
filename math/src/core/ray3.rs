use super::{Point3, Vec3};
/// 3D 射线，包含起点和方向（单位向量）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray3 {
    pub origin: Point3,
    pub dir: Vec3,
}
/// 射线相关的方法实现。
impl Ray3 {
    pub fn new(origin: Point3, direction: Vec3) -> Self {
        let dir = direction.normalize_or_zero();
        Self { origin, dir }
    }

    pub fn at(&self, t: f32) -> Point3 {
        self.origin + self.dir * t
    }
}
