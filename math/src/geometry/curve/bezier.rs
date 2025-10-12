use crate::math::{Point2, Point3};
use super::traits::Curve;

pub struct BezierCurve<P> {
    pub control_points: Vec<P>,
}

impl BezierCurve<Point2> {
    pub fn new_2d(points: Vec<Point2>) -> Self { Self { control_points: points } }
}
impl BezierCurve<Point3> {
    pub fn new_3d(points: Vec<Point3>) -> Self { Self { control_points: points } }
}

// De Casteljau 算法 (这里给 2D/3D 特化实现)
impl Curve<Point2> for BezierCurve<Point2> {
    fn point_at(&self, t: f32) -> Point2 { /* ... */ Point2::default() }
    fn tangent_at(&self, t: f32) -> Point2 { /* ... */ Point2::default() }
}
impl Curve<Point3> for BezierCurve<Point3> {
    fn point_at(&self, t: f32) -> Point3 { /* ... */ Point3::default() }
    fn tangent_at(&self, t: f32) -> Point3 { /* ... */ Point3::default() }
}

// Type alias (用户调用更直观)
pub type Bezier2D = BezierCurve<Point2>;
pub type Bezier3D = BezierCurve<Point3>;