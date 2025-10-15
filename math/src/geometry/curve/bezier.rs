use super::traits::{Curve, CurvePoint};
use crate::{Point2, Point3};

/// De Casteljau 算法求值的贝塞尔曲线。
pub struct BezierCurve<P: CurvePoint> {
    pub control_points: Vec<P>,
}

impl<P: CurvePoint> BezierCurve<P> {
    pub fn new(points: Vec<P>) -> Self {
        Self {
            control_points: points,
        }
    }

    fn evaluate_vector(&self, t: f32) -> P::Vector {
        let count = self.control_points.len();
        if count == 0 {
            return <P::Vector as Default>::default();
        }
        if count == 1 {
            return self.control_points[0].to_vec();
        }

        let mut tmp: Vec<P::Vector> = self
            .control_points
            .iter()
            .copied()
            .map(|p| p.to_vec())
            .collect();
        let t = t.clamp(0.0, 1.0);
        let inv_t = 1.0 - t;
        for level in 1..count {
            for i in 0..(count - level) {
                tmp[i] = tmp[i] * inv_t + tmp[i + 1] * t;
            }
        }
        tmp[0]
    }

    fn evaluate_derivative_vector(&self, t: f32) -> P::Vector {
        let count = self.control_points.len();
        if count < 2 {
            return <P::Vector as Default>::default();
        }

        let degree = (count - 1) as f32;
        let mut derivative_points: Vec<P::Vector> = self
            .control_points
            .windows(2)
            .map(|pair| (pair[1].to_vec() - pair[0].to_vec()) * degree)
            .collect();

        if derivative_points.is_empty() {
            return <P::Vector as Default>::default();
        }

        let steps = derivative_points.len();
        let t = t.clamp(0.0, 1.0);
        let inv_t = 1.0 - t;
        for level in 1..steps {
            for i in 0..(steps - level) {
                derivative_points[i] = derivative_points[i] * inv_t + derivative_points[i + 1] * t;
            }
        }
        derivative_points[0]
    }
}

impl<P> Curve<P> for BezierCurve<P>
where
    P: CurvePoint,
{
    fn point_at(&self, t: f32) -> P {
        if self.control_points.is_empty() {
            return P::default();
        }
        <P as CurvePoint>::from_vec(self.evaluate_vector(t))
    }

    fn tangent_at(&self, t: f32) -> P::Vector {
        self.evaluate_derivative_vector(t)
    }
}

impl BezierCurve<Point2> {
    pub fn new_2d(points: Vec<Point2>) -> Self {
        Self::new(points)
    }
}

impl BezierCurve<Point3> {
    pub fn new_3d(points: Vec<Point3>) -> Self {
        Self::new(points)
    }
}

// Type alias (用户调用更直观)
pub type Bezier2D = BezierCurve<Point2>;
pub type Bezier3D = BezierCurve<Point3>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Vec3;

    #[test]
    fn bezier_point_matches_midpoint() {
        let curve = BezierCurve::new_2d(vec![
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 2.0),
            Point2::new(2.0, 0.0),
        ]);
        let point = curve.point_at(0.5);
        assert!((point.x - 1.0).abs() < 1e-5);
        assert!((point.y - 1.0).abs() < 1e-5);
    }

    #[test]
    fn bezier_tangent_is_derivative() {
        let curve = BezierCurve::new_2d(vec![
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 2.0),
            Point2::new(2.0, 0.0),
        ]);
        let tangent = curve.tangent_at(0.5);
        assert!((tangent.x - 2.0).abs() < 1e-5);
        assert!(tangent.y.abs() < 1e-5);
    }

    #[test]
    fn bezier_3d_support() {
        let curve = BezierCurve::new_3d(vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(1.0, 1.0, 1.0),
        ]);
        let point = curve.point_at(0.5);
        assert!((point.x - 0.25).abs() < 1e-5);
        assert!((point.y - 0.75).abs() < 1e-5);
        assert!((point.z - 0.25).abs() < 1e-5);

        let tangent = curve.tangent_at(0.5);
        let expected = Vec3::new(1.0, 1.0, 1.0);
        assert!((tangent.x - expected.x).abs() < 1e-5);
        assert!((tangent.y - expected.y).abs() < 1e-5);
        assert!((tangent.z - expected.z).abs() < 1e-5);
    }
}
