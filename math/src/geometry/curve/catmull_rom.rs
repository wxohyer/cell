use crate::math::{Point2, Point3};
use super::traits::Curve;

pub struct CatmullRomSpline<P> {
    pub points: Vec<P>,
    pub alpha: f32, // 0.5 = centripetal
}

impl Curve<Point2> for CatmullRomSpline<Point2> {
    fn point_at(&self, t: f32) -> Point2 { /* ... */ Point2::default() }
    fn tangent_at(&self, t: f32) -> Point2 { /* ... */ Point2::default() }
}
impl Curve<Point3> for CatmullRomSpline<Point3> {
    fn point_at(&self, t: f32) -> Point3 { /* ... */ Point3::default() }
    fn tangent_at(&self, t: f32) -> Point3 { /* ... */ Point3::default() }
}

pub type CatmullRom2D = CatmullRomSpline<Point2>;
pub type CatmullRom3D = CatmullRomSpline<Point3>;