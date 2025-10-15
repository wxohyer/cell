use super::traits::{Curve, CurvePoint};
use crate::{Point2, Point3};

pub struct BSplineCurve<P: CurvePoint> {
    pub control_points: Vec<P>,
    pub degree: usize,
    pub knots: Vec<f32>,
}

impl<P: CurvePoint> BSplineCurve<P> {
    pub fn new(points: Vec<P>, degree: usize) -> Self {
        let knots = Self::uniform_knots(points.len(), degree);
        Self::with_custom_knots(points, degree, knots)
    }

    pub fn with_custom_knots(points: Vec<P>, degree: usize, knots: Vec<f32>) -> Self {
        assert!(points.len() >= degree + 1, "需要至少 degree + 1 个控制点");
        assert_eq!(points.len() + degree + 1, knots.len(), "节点向量长度不匹配");
        Self {
            control_points: points,
            degree,
            knots,
        }
    }

    fn uniform_knots(control_count: usize, degree: usize) -> Vec<f32> {
        assert!(control_count >= degree + 1, "需要至少 degree + 1 个控制点");
        let knot_count = control_count + degree + 1;
        let mut knots = vec![0.0; knot_count];
        let interior = control_count.saturating_sub(degree + 1);
        if interior > 0 {
            let denom = (interior + 1) as f32;
            for i in 0..interior {
                knots[degree + 1 + i] = (i + 1) as f32 / denom;
            }
        }
        for i in control_count..knot_count {
            knots[i] = 1.0;
        }
        knots
    }

    fn clamp_parameter(&self, t: f32) -> f32 {
        if self.knots.is_empty() {
            return 0.0;
        }
        let start = self.knots[self.degree];
        let end = self.knots[self.knots.len() - self.degree - 1];
        if (end - start).abs() <= f32::EPSILON {
            return start;
        }
        (start + (end - start) * t.clamp(0.0, 1.0)).clamp(start, end)
    }

    fn basis(&self, i: usize, degree: usize, t: f32) -> f32 {
        if degree == 0 {
            let left = self.knots[i];
            let right = self.knots[i + 1];
            if (t >= left && t < right)
                || (t == *self.knots.last().unwrap() && t >= left && t <= right)
            {
                1.0
            } else {
                0.0
            }
        } else {
            let mut term1 = 0.0;
            let denom1 = self.knots[i + degree] - self.knots[i];
            if denom1 > 0.0 {
                term1 = (t - self.knots[i]) / denom1 * self.basis(i, degree - 1, t);
            }
            let mut term2 = 0.0;
            let denom2 = self.knots[i + degree + 1] - self.knots[i + 1];
            if denom2 > 0.0 {
                term2 =
                    (self.knots[i + degree + 1] - t) / denom2 * self.basis(i + 1, degree - 1, t);
            }
            term1 + term2
        }
    }

    fn basis_derivative(&self, i: usize, degree: usize, t: f32) -> f32 {
        if degree == 0 {
            return 0.0;
        }
        let mut term1 = 0.0;
        let denom1 = self.knots[i + degree] - self.knots[i];
        if denom1 > 0.0 {
            term1 = degree as f32 / denom1 * self.basis(i, degree - 1, t);
        }
        let mut term2 = 0.0;
        let denom2 = self.knots[i + degree + 1] - self.knots[i + 1];
        if denom2 > 0.0 {
            term2 = degree as f32 / denom2 * self.basis(i + 1, degree - 1, t);
        }
        term1 - term2
    }
}

impl<P> Curve<P> for BSplineCurve<P>
where
    P: CurvePoint,
{
    fn point_at(&self, t: f32) -> P {
        if self.control_points.is_empty() {
            return P::default();
        }
        let u = self.clamp_parameter(t);
        let mut result = <P as CurvePoint>::Vector::default();
        for (i, point) in self.control_points.iter().enumerate() {
            let weight = self.basis(i, self.degree, u);
            if weight != 0.0 {
                result += point.to_vec() * weight;
            }
        }
        <P as CurvePoint>::from_vec(result)
    }

    fn tangent_at(&self, t: f32) -> P::Vector {
        if self.control_points.is_empty() {
            return <P as CurvePoint>::Vector::default();
        }
        let u = self.clamp_parameter(t);
        let mut result = <P as CurvePoint>::Vector::default();
        for (i, point) in self.control_points.iter().enumerate() {
            let weight = self.basis_derivative(i, self.degree, u);
            if weight != 0.0 {
                result += point.to_vec() * weight;
            }
        }
        result
    }
}

impl BSplineCurve<Point2> {
    pub fn new_2d(points: Vec<Point2>, degree: usize) -> Self {
        Self::new(points, degree)
    }
}

impl BSplineCurve<Point3> {
    pub fn new_3d(points: Vec<Point3>, degree: usize) -> Self {
        Self::new(points, degree)
    }
}

pub type BSpline2D = BSplineCurve<Point2>;
pub type BSpline3D = BSplineCurve<Point3>;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bspline_linear_matches_lerp() {
        let curve = BSplineCurve::new_2d(vec![Point2::new(0.0, 0.0), Point2::new(1.0, 1.0)], 1);
        let mid = curve.point_at(0.5);
        assert!((mid.x - 0.5).abs() < 1e-5);
        assert!((mid.y - 0.5).abs() < 1e-5);
    }

    #[test]
    fn bspline_derivative_matches_forward_difference() {
        let curve = BSplineCurve::new_3d(
            vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(2.0, 1.0, 0.0),
                Point3::new(3.0, 1.0, 0.0),
            ],
            2,
        );
        let t = 0.4_f32;
        let dt = 1e-3_f32;
        let forward = curve.point_at((t + dt).min(1.0_f32));
        let backward = curve.point_at((t - dt).max(0.0_f32));
        let derivative = curve.tangent_at(t);
        let numerical = (forward - backward) / (2.0 * dt);
        assert!((derivative.x - numerical.x).abs() < 1e-3);
        assert!((derivative.y - numerical.y).abs() < 1e-3);
        assert!((derivative.z - numerical.z).abs() < 1e-3);
    }
}
