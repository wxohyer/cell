use super::traits::{Curve, CurvePoint, CurveVector};
use crate::{Point2, Point3};

pub struct CatmullRomSpline<P: CurvePoint> {
    pub points: Vec<P>,
    pub alpha: f32, // 0.5 = centripetal
}

impl<P: CurvePoint> CatmullRomSpline<P> {
    pub fn new(points: Vec<P>) -> Self {
        Self { points, alpha: 0.5 }
    }

    fn clamp_t(&self, t: f32) -> f32 {
        t.clamp(0.0, 1.0)
    }

    fn evaluate_segment_vector(&self, center: usize, t: f32) -> P::Vector {
        if self.points.len() < 2 {
            return self.points.first().map(|p| p.to_vec()).unwrap_or_default();
        }
        let count = self.points.len();
        let index = |offset: isize| -> usize {
            let idx = center as isize + offset;
            idx.clamp(0, count as isize - 1) as usize
        };
        let p0 = self.points[index(-1)].to_vec();
        let p1 = self.points[index(0)].to_vec();
        let p2 = self.points[index(1)].to_vec();
        let p3 = self.points[index(2)].to_vec();
        let alpha = self.alpha.max(0.0);

        let t0 = 0.0;
        let mut t1 = t0 + (p1 - p0).length().powf(alpha);
        if t1 == t0 {
            t1 = t0 + 1.0;
        }

        let mut t2 = t1 + (p2 - p1).length().powf(alpha);
        if t2 == t1 {
            t2 = t1 + 1.0;
        }

        let mut t3 = t2 + (p3 - p2).length().powf(alpha);
        if t3 == t2 {
            t3 = t2 + 1.0;
        }

        let t = t1 + (t2 - t1) * t;

        let a1 = p0 * ((t1 - t) / (t1 - t0)) + p1 * ((t - t0) / (t1 - t0));
        let a2 = p1 * ((t2 - t) / (t2 - t1)) + p2 * ((t - t1) / (t2 - t1));
        let a3 = p2 * ((t3 - t) / (t3 - t2)) + p3 * ((t - t2) / (t3 - t2));

        let b1 = a1 * ((t2 - t) / (t2 - t0)) + a2 * ((t - t0) / (t2 - t0));
        let b2 = a2 * ((t3 - t) / (t3 - t1)) + a3 * ((t - t1) / (t3 - t1));

        b1 * ((t2 - t) / (t2 - t1)) + b2 * ((t - t1) / (t2 - t1))
    }

    fn evaluate_vector(&self, t: f32) -> P::Vector {
        if self.points.len() < 2 {
            return self.points.first().map(|p| p.to_vec()).unwrap_or_default();
        }
        let interior = (self.points.len() - 2).max(1);
        let t = self.clamp_t(t);
        let scaled = t * interior as f32;
        let mut segment = scaled.floor() as usize;
        if segment >= interior {
            segment = interior - 1;
        }
        let local_t = scaled - segment as f32;
        let center = (segment + 1).min(self.points.len() - 2);
        self.evaluate_segment_vector(center, local_t)
    }

    fn tangent_vector(&self, t: f32) -> P::Vector {
        let dt = 1.0e-3;
        let t0 = (t - dt).max(0.0);
        let t1 = (t + dt).min(1.0);
        let p0 = self.evaluate_vector(t0);
        let p1 = self.evaluate_vector(t1);
        if (t1 - t0).abs() <= f32::EPSILON {
            return <P as CurvePoint>::Vector::default();
        }
        (p1 - p0) / (t1 - t0)
    }
}

impl<P> Curve<P> for CatmullRomSpline<P>
where
    P: CurvePoint,
{
    fn point_at(&self, t: f32) -> P {
        if self.points.is_empty() {
            return P::default();
        }
        <P as CurvePoint>::from_vec(self.evaluate_vector(t))
    }

    fn tangent_at(&self, t: f32) -> P::Vector {
        self.tangent_vector(t)
    }
}

impl CatmullRomSpline<Point2> {
    pub fn new_2d(points: Vec<Point2>) -> Self {
        Self::new(points)
    }
}

impl CatmullRomSpline<Point3> {
    pub fn new_3d(points: Vec<Point3>) -> Self {
        Self::new(points)
    }
}

pub type CatmullRom2D = CatmullRomSpline<Point2>;
pub type CatmullRom3D = CatmullRomSpline<Point3>;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catmull_rom_passes_through_middle_points() {
        let spline = CatmullRomSpline {
            points: vec![
                Point2::new(0.0, 0.0),
                Point2::new(1.0, 1.0),
                Point2::new(2.0, 1.0),
                Point2::new(3.0, 0.0),
            ],
            alpha: 0.5,
        };
        let point = spline.point_at(0.5);
        assert!((point.x - 2.0).abs() < 1e-5);
    }

    #[test]
    fn catmull_rom_tangent_matches_finite_difference() {
        let spline = CatmullRomSpline {
            points: vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(2.0, 1.0, 0.0),
                Point3::new(3.0, 1.0, 1.0),
            ],
            alpha: 0.5,
        };
        let t = 0.35_f32;
        let dt = 1e-3_f32;
        let forward = spline.point_at((t + dt).min(1.0_f32));
        let backward = spline.point_at((t - dt).max(0.0_f32));
        let tangent = spline.tangent_at(t);
        let numerical = (forward - backward) / (2.0 * dt);
        assert!((tangent.x - numerical.x).abs() < 1e-3);
        assert!((tangent.y - numerical.y).abs() < 1e-3);
        assert!((tangent.z - numerical.z).abs() < 1e-3);
    }

    #[test]
    fn catmull_rom_handles_coincident_control_points() {
        let point = Point2::new(2.0, -3.0);
        let spline = CatmullRomSpline::new_2d(vec![point; 4]);

        let evaluated = spline.point_at(0.5);
        assert_eq!(evaluated, point);
    }
}
