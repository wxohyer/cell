use super::{Point3, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray3 {
    pub origin: Point3,
    pub dir: Vec3,
}

impl Ray3 {
    pub fn new(origin: Point3, direction: Vec3) -> Self {
        let dir = direction.normalize_or_zero();
        Self { origin, dir }
    }

    pub fn at(&self, t: f32) -> Point3 {
        self.origin + self.dir * t
    }
}
