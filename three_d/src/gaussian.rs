//! Validated, source-independent static anisotropic Gaussian radiance fields.
use crate::projection::WorldBounds;
use sha2::{Digest, Sha256};

pub const MAX_GAUSSIANS: usize = 500_000;
pub const SH_DC: f32 = 0.282_094_8;

#[derive(Clone, Debug, PartialEq)]
pub struct GaussianSplat {
    pub position: [f32; 3],
    /// Activated standard deviations, not logarithms.
    pub scale: [f32; 3],
    pub rotation_wxyz: [f32; 4],
    /// Activated alpha, not a logit.
    pub opacity: f32,
    /// Real SH coefficients in degree order; each coefficient stores RGB.
    pub sh: [[f32; 3]; 16],
}

#[derive(Clone, Debug)]
pub struct GaussianCloud {
    splats: Vec<GaussianSplat>,
    sh_degree: u8,
    fingerprint: [u8; 32],
    pub bounds: WorldBounds,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GaussianError {
    #[error("Gaussian count must be 1..=500000 and SH degree 0..=3")]
    Budget,
    #[error("Gaussian {0} has invalid position, positive scale, quaternion, opacity or SH")]
    Invalid(usize),
}

impl GaussianCloud {
    pub fn new(mut splats: Vec<GaussianSplat>, sh_degree: u8) -> Result<Self, GaussianError> {
        if splats.is_empty() || splats.len() > MAX_GAUSSIANS || sh_degree > 3 {
            return Err(GaussianError::Budget);
        }
        let mut bounds = WorldBounds {
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
        };
        for (index, splat) in splats.iter_mut().enumerate() {
            let norm = splat
                .rotation_wxyz
                .iter()
                .map(|&v| (v as f64).powi(2))
                .sum::<f64>()
                .sqrt();
            if !splat
                .position
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 1e12)
                || !splat
                    .scale
                    .iter()
                    .all(|v| v.is_finite() && *v > 0. && *v <= 1e12)
                || !norm.is_finite()
                || norm < 1e-12
                || !splat.opacity.is_finite()
                || !(0. ..=1.).contains(&splat.opacity)
                || !splat
                    .sh
                    .iter()
                    .flatten()
                    .all(|v| v.is_finite() && v.abs() <= 1e6)
            {
                return Err(GaussianError::Invalid(index));
            }
            for value in &mut splat.rotation_wxyz {
                *value = (*value as f64 / norm) as f32;
            }
            let cov = splat.covariance();
            for (axis, diagonal) in [cov[0], cov[3], cov[5]].into_iter().enumerate() {
                let radius = 3. * (diagonal as f64).sqrt();
                bounds.min[axis] = bounds.min[axis].min(splat.position[axis] as f64 - radius);
                bounds.max[axis] = bounds.max[axis].max(splat.position[axis] as f64 + radius);
            }
        }
        let mut digest = Sha256::new();
        digest.update(b"cell.gaussian.validated.v1");
        digest.update([sh_degree]);
        digest.update((splats.len() as u64).to_le_bytes());
        for splat in &splats {
            for value in splat
                .position
                .iter()
                .chain(&splat.scale)
                .chain(&splat.rotation_wxyz)
                .chain(std::iter::once(&splat.opacity))
                .chain(splat.sh.iter().flatten())
            {
                digest.update(value.to_le_bytes());
            }
        }
        Ok(Self {
            fingerprint: digest.finalize().into(),
            splats,
            sh_degree,
            bounds,
        })
    }
    pub fn fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }
    pub fn splats(&self) -> &[GaussianSplat] {
        &self.splats
    }
    pub fn len(&self) -> usize {
        self.splats.len()
    }
    pub fn is_empty(&self) -> bool {
        self.splats.is_empty()
    }
    pub fn sh_degree(&self) -> u8 {
        self.sh_degree
    }
}

impl GaussianSplat {
    /// Upper triangle of R diag(scale²) Rᵀ: xx, xy, xz, yy, yz, zz.
    pub fn covariance(&self) -> [f32; 6] {
        let [w, x, y, z] = self.rotation_wxyz;
        let r = [
            [
                1. - 2. * (y * y + z * z),
                2. * (x * y - w * z),
                2. * (x * z + w * y),
            ],
            [
                2. * (x * y + w * z),
                1. - 2. * (x * x + z * z),
                2. * (y * z - w * x),
            ],
            [
                2. * (x * z - w * y),
                2. * (y * z + w * x),
                1. - 2. * (x * x + y * y),
            ],
        ];
        [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)].map(|(a, b)| {
            (0..3)
                .map(|k| r[a][k] * r[b][k] * self.scale[k] * self.scale[k])
                .sum()
        })
    }

    /// Baked display RGB from a normalized eye-to-splat direction. This is not relightable PBR.
    pub fn color(&self, degree: u8, direction: [f32; 3]) -> [f32; 3] {
        let [x, y, z] = direction;
        let (xx, yy, zz) = (x * x, y * y, z * z);
        let basis = [
            SH_DC,
            -0.488_602_52 * y,
            0.488_602_52 * z,
            -0.488_602_52 * x,
            1.092_548_5 * x * y,
            -1.092_548_5 * y * z,
            0.315_391_57 * (2. * zz - xx - yy),
            -1.092_548_5 * x * z,
            0.546_274_24 * (xx - yy),
            -0.590_043_6 * y * (3. * xx - yy),
            2.890_611_4 * x * y * z,
            -0.457_045_8 * y * (4. * zz - xx - yy),
            0.373_176_34 * z * (2. * zz - 3. * xx - 3. * yy),
            -0.457_045_8 * x * (4. * zz - xx - yy),
            1.445_305_7 * z * (xx - yy),
            -0.590_043_6 * x * (xx - 3. * yy),
        ];
        let count = (usize::from(degree.min(3)) + 1).pow(2);
        [0, 1, 2].map(|channel| {
            (0.5 + (0..count)
                .map(|i| basis[i] * self.sh[i][channel])
                .sum::<f32>())
            .max(0.)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn splat() -> GaussianSplat {
        GaussianSplat {
            position: [0.; 3],
            scale: [2., 1., 0.5],
            rotation_wxyz: [1., 0., 0., 0.],
            opacity: 0.7,
            sh: [[0.; 3]; 16],
        }
    }
    #[test]
    fn fingerprint_tracks_validated_content_and_sh_degree() {
        let a = GaussianCloud::new(vec![splat()], 0).unwrap();
        assert_eq!(a.fingerprint(), a.clone().fingerprint());
        assert_eq!(
            a.fingerprint(),
            GaussianCloud::new(vec![splat()], 0).unwrap().fingerprint()
        );
        assert_ne!(
            a.fingerprint(),
            GaussianCloud::new(vec![splat()], 1).unwrap().fingerprint()
        );
        let mut changed = splat();
        changed.sh[15][2] = 0.25;
        assert_ne!(
            a.fingerprint(),
            GaussianCloud::new(vec![changed], 0).unwrap().fingerprint()
        );
    }
    #[test]
    fn covariance_rotates_anisotropy_and_bounds_include_three_sigma() {
        let mut point = splat();
        let half = std::f32::consts::FRAC_1_SQRT_2;
        point.rotation_wxyz = [half * 2., 0., 0., half * 2.];
        let cloud = GaussianCloud::new(vec![point], 0).unwrap();
        let cov = cloud.splats()[0].covariance();
        assert!((cov[0] - 1.).abs() < 1e-5 && (cov[3] - 4.).abs() < 1e-5);
        assert!((cloud.bounds.max[1] - 6.).abs() < 1e-5);
    }
    #[test]
    fn sh_is_view_dependent_and_invalid_values_fail() {
        let mut point = splat();
        point.sh[3] = [1., 0., 0.];
        assert!(point.color(1, [1., 0., 0.])[0] < point.color(1, [-1., 0., 0.])[0]);
        point.opacity = f32::NAN;
        assert!(GaussianCloud::new(vec![point], 1).is_err());
        assert!(GaussianCloud::new(vec![splat()], 4).is_err());
    }
}
