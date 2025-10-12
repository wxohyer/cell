use super::{Point3, Vec3};

pub trait Transform3 {
    fn transform_point(&self, point: Point3) -> Point3;
    fn transform_vector(&self, vector: Vec3) -> Vec3;
}
