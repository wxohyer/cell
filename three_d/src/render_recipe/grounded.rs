//! Camera-visible finite dome with a planar floor. It never changes illumination.
use serde::{Deserialize, Serialize};

/// Coordinates use the same relative world frame as the captured camera.
/// Profile: `dome-plane-v1`; not a geometric floor or an illumination modifier.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundedBackground {
    pub capture_height: f32,
    pub radius: f32,
    pub ground_height: f32,
    pub center: [f32; 2],
}
impl Default for GroundedBackground {
    fn default() -> Self {
        Self {
            capture_height: 2.,
            radius: 20.,
            ground_height: 0.,
            center: [0.; 2],
        }
    }
}
impl GroundedBackground {
    pub fn validate(self) -> Result<(), &'static str> {
        if [
            self.capture_height,
            self.radius,
            self.ground_height,
            self.center[0],
            self.center[1],
        ]
        .iter()
        .any(|v| !v.is_finite() || v.abs() > 1e18)
            || self.capture_height <= 0.
            || self.radius <= self.capture_height
            || self.radius < 1e-12
        {
            return Err("invalid bounded grounded background dome");
        }
        Ok(())
    }
    /// Two vec4 uniforms; all-zero means disabled. Scale geometry to unit radius
    /// before intersections so radius squared cannot overflow the GPU f32 range.
    pub fn uniforms(self) -> [[f32; 4]; 2] {
        [
            [self.capture_height, self.radius, self.ground_height, 1.],
            [self.center[0], self.center[1], 0., 0.],
        ]
    }
    pub fn rebase(self, delta: [f64; 3]) -> Result<Self, &'static str> {
        let mut result = self;
        for (index, axis) in [0, 2].into_iter().enumerate() {
            if delta[axis] != 0. {
                result.center[index] = (self.center[index] as f64 + delta[axis]) as f32;
            }
        }
        if delta[1] != 0. {
            result.ground_height = (self.ground_height as f64 + delta[1]) as f32;
        }
        result.validate()?;
        Ok(result)
    }
    /// CPU counterpart of the shared shader projection. Outside the dome, below
    /// the floor, tangent, zero-length or invalid rays retain the ordinary sky.
    pub fn direction(self, origin: [f32; 3], direction: [f32; 3]) -> [f32; 3] {
        if self.validate().is_err() {
            return direction;
        }
        let normalize = |v: [f64; 3]| {
            let length = v.iter().map(|x| x * x).sum::<f64>().sqrt();
            v.map(|x| x / length)
        };
        let raw = direction.map(f64::from);
        let square = raw.iter().map(|x| x * x).sum::<f64>();
        if !square.is_finite() || square == 0. {
            return direction;
        }
        let d = normalize(raw);
        let height = self.capture_height as f64 / self.radius as f64;
        let c = [
            self.center[0] as f64,
            self.ground_height as f64 + self.capture_height as f64,
            self.center[1] as f64,
        ];
        let o = std::array::from_fn::<_, 3, _>(|i| (origin[i] as f64 - c[i]) / self.radius as f64);
        let squared = o.iter().map(|v| v * v).sum::<f64>();
        if !squared.is_finite() || squared >= 1. || o[1] < -height {
            return direction;
        }
        let along = (0..3).map(|i| o[i] * d[i]).sum::<f64>();
        let disc = along * along + 1. - squared;
        if disc <= 0. {
            return direction;
        }
        let mut distance = -along + disc.sqrt();
        if d[1] < -1e-12 {
            let plane = (-height - o[1]) / d[1];
            if plane >= 0. && plane < distance {
                distance = plane;
            }
        }
        let hit = std::array::from_fn(|i| o[i] + distance * d[i]);
        normalize(hit).map(|v| v as f32)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn planar_floor_and_sky_are_finite_and_rebase_invariant() {
        let dome = GroundedBackground {
            capture_height: 2.,
            radius: 20.,
            ground_height: 0.,
            center: [0.; 2],
        };
        assert_eq!(dome.direction([0., 2., 0.], [0., -1., 0.]), [0., -1., 0.]);
        let below = dome.direction([3., 2., 0.], [0., -1., 0.]);
        assert!(below[0] > 0.8 && below[1] < -0.5);
        let above = dome.direction([3., 2., 0.], [0., 1., 0.]);
        assert!((above[0] - 0.15).abs() < 1e-6 && above[1] > 0.98);
        let shifted = dome.rebase([100., -30., -200.]).unwrap();
        assert_eq!(shifted.direction([103., -28., -200.], [0., -1., 0.]), below);
        assert_eq!(dome.direction([30., 2., 0.], [1., 0., 0.]), [1., 0., 0.]);
        assert_eq!(dome.direction([0., -1., 0.], [0., -1., 0.]), [0., -1., 0.]);
        for bad in [0., 2., f32::NAN, f32::INFINITY] {
            assert!(
                GroundedBackground {
                    radius: bad,
                    ..dome
                }
                .validate()
                .is_err()
            );
        }
    }
}
