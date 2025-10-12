use super::{Point3, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub normal: Vec3,
    pub d: f32,
}

impl Plane {
    pub fn from_point_normal(point: Point3, normal: Vec3) -> Self {
        let normal = normal.normalize_or_zero();
        let d = -normal.dot(point.into());
        Self { normal, d }
    }

    pub fn from_points(a: Point3, b: Point3, c: Point3) -> Option<Self> {
        let ab = b - a;
        let ac = c - a;
        let normal = ab.cross(ac).normalize_or_zero();
        if normal.length_squared() <= 1.0e-8 {
            return None;
        }
        let d = -normal.dot(a.into());
        Some(Self { normal, d })
    }

    pub fn distance_to_point(&self, point: Point3) -> f32 {
        self.normal.dot(point.into()) + self.d
    }

    pub fn project_point(&self, point: Point3) -> Point3 {
        let distance = self.distance_to_point(point);
        point - self.normal * distance
    }
}
