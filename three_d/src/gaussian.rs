//! Validated, source-independent static anisotropic Gaussian radiance fields.
use crate::projection::WorldBounds;
use math::core::Affine3d;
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
    pub fn retained_bytes(&self) -> u64 {
        (self.splats.capacity() as u64)
            .saturating_mul(std::mem::size_of::<GaussianSplat>() as u64)
            .saturating_add(std::mem::size_of::<Self>() as u64)
    }
    pub fn is_empty(&self) -> bool {
        self.splats.is_empty()
    }
    pub fn sh_degree(&self) -> u8 {
        self.sh_degree
    }

    /// Bake one Scene instance's affine transform into centers and covariance. Keeping all
    /// instances in one returned cloud gives the renderer one global transparency sort.
    pub fn transformed(&self, world: Affine3d) -> Result<Self, GaussianError> {
        if !world.is_finite() {
            return Err(GaussianError::Invalid(0));
        }
        let columns = world.columns();
        let linear: [[f64; 3]; 3] =
            std::array::from_fn(|row| std::array::from_fn(|column| columns[column][row]));
        let mut splats = Vec::with_capacity(self.splats.len());
        for (index, source) in self.splats.iter().enumerate() {
            let covariance = source.covariance();
            let covariance = [
                [
                    covariance[0] as f64,
                    covariance[1] as f64,
                    covariance[2] as f64,
                ],
                [
                    covariance[1] as f64,
                    covariance[3] as f64,
                    covariance[4] as f64,
                ],
                [
                    covariance[2] as f64,
                    covariance[4] as f64,
                    covariance[5] as f64,
                ],
            ];
            let left = multiply(linear, covariance);
            let transformed = multiply(left, transpose(linear));
            let Some((scale, rotation_wxyz)) = covariance_axes(transformed) else {
                return Err(GaussianError::Invalid(index));
            };
            let position = world.transform_point(source.position.map(f64::from));
            splats.push(GaussianSplat {
                position: position.map(|value| value as f32),
                scale,
                rotation_wxyz,
                opacity: source.opacity,
                // SH coefficients remain in the source basis. Degree-zero data is exact; higher
                // degrees retain radiance content while a future relightable format can rotate it.
                sh: source.sh,
            });
        }
        Self::new(splats, self.sh_degree)
    }
}

fn transpose(value: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|row| std::array::from_fn(|column| value[column][row]))
}
fn multiply(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| (0..3).map(|k| a[row][k] * b[k][column]).sum())
    })
}
fn determinant(value: [[f64; 3]; 3]) -> f64 {
    value[0][0] * (value[1][1] * value[2][2] - value[1][2] * value[2][1])
        - value[0][1] * (value[1][0] * value[2][2] - value[1][2] * value[2][0])
        + value[0][2] * (value[1][0] * value[2][1] - value[1][1] * value[2][0])
}
fn covariance_axes(mut value: [[f64; 3]; 3]) -> Option<([f32; 3], [f32; 4])> {
    let mut axes = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    for _ in 0..24 {
        let (p, q) = [(0, 1), (0, 2), (1, 2)]
            .into_iter()
            .max_by(|&(ap, aq), &(bp, bq)| value[ap][aq].abs().total_cmp(&value[bp][bq].abs()))?;
        if value[p][q].abs() <= 1e-12 * (value[p][p].abs() + value[q][q].abs()).max(1.) {
            break;
        }
        let angle = 0.5 * (2. * value[p][q]).atan2(value[q][q] - value[p][p]);
        let (s, c) = angle.sin_cos();
        for row in 0..3 {
            let rp = value[row][p];
            let rq = value[row][q];
            value[row][p] = c * rp - s * rq;
            value[row][q] = s * rp + c * rq;
        }
        for column in 0..3 {
            let rp = value[p][column];
            let rq = value[q][column];
            value[p][column] = c * rp - s * rq;
            value[q][column] = s * rp + c * rq;
        }
        for row in 0..3 {
            let rp = axes[row][p];
            let rq = axes[row][q];
            axes[row][p] = c * rp - s * rq;
            axes[row][q] = s * rp + c * rq;
        }
    }
    let mut order = [0, 1, 2];
    order.sort_by(|&a, &b| value[b][b].total_cmp(&value[a][a]));
    let eigenvalues = order.map(|axis| value[axis][axis]);
    if eigenvalues
        .iter()
        .any(|value| !value.is_finite() || *value <= 0.)
    {
        return None;
    }
    let mut rotation: [[f64; 3]; 3] =
        std::array::from_fn(|row| std::array::from_fn(|column| axes[row][order[column]]));
    if determinant(rotation) < 0. {
        for row in &mut rotation {
            row[2] = -row[2];
        }
    }
    let quaternion = matrix_quaternion(rotation)?;
    Some((
        eigenvalues.map(|value| value.sqrt() as f32),
        quaternion.map(|value| value as f32),
    ))
}
fn matrix_quaternion(matrix: [[f64; 3]; 3]) -> Option<[f64; 4]> {
    let trace = matrix[0][0] + matrix[1][1] + matrix[2][2];
    let (w, x, y, z) = if trace > 0. {
        let s = (trace + 1.).sqrt() * 2.;
        (
            0.25 * s,
            (matrix[2][1] - matrix[1][2]) / s,
            (matrix[0][2] - matrix[2][0]) / s,
            (matrix[1][0] - matrix[0][1]) / s,
        )
    } else if matrix[0][0] > matrix[1][1] && matrix[0][0] > matrix[2][2] {
        let s = (1. + matrix[0][0] - matrix[1][1] - matrix[2][2]).sqrt() * 2.;
        (
            (matrix[2][1] - matrix[1][2]) / s,
            0.25 * s,
            (matrix[0][1] + matrix[1][0]) / s,
            (matrix[0][2] + matrix[2][0]) / s,
        )
    } else if matrix[1][1] > matrix[2][2] {
        let s = (1. + matrix[1][1] - matrix[0][0] - matrix[2][2]).sqrt() * 2.;
        (
            (matrix[0][2] - matrix[2][0]) / s,
            (matrix[0][1] + matrix[1][0]) / s,
            0.25 * s,
            (matrix[1][2] + matrix[2][1]) / s,
        )
    } else {
        let s = (1. + matrix[2][2] - matrix[0][0] - matrix[1][1]).sqrt() * 2.;
        (
            (matrix[1][0] - matrix[0][1]) / s,
            (matrix[0][2] + matrix[2][0]) / s,
            (matrix[1][2] + matrix[2][1]) / s,
            0.25 * s,
        )
    };
    let norm = (w * w + x * x + y * y + z * z).sqrt();
    (norm.is_finite() && norm > 1e-12).then(|| [w / norm, x / norm, y / norm, z / norm])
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
    fn affine_instance_bakes_center_and_full_covariance() {
        let cloud = GaussianCloud::new(vec![splat()], 0).unwrap();
        let world = Affine3d::from_scale_rotation_translation(
            [2., 3., 0.5],
            [
                0.,
                0.,
                std::f64::consts::FRAC_1_SQRT_2,
                std::f64::consts::FRAC_1_SQRT_2,
            ],
            [5., -2., 7.],
        );
        let transformed = cloud.transformed(world).unwrap();
        assert_eq!(transformed.splats()[0].position, [5., -2., 7.]);
        let source = cloud.splats()[0].covariance();
        let source = [
            [source[0] as f64, source[1] as f64, source[2] as f64],
            [source[1] as f64, source[3] as f64, source[4] as f64],
            [source[2] as f64, source[4] as f64, source[5] as f64],
        ];
        let columns = world.columns();
        let linear = std::array::from_fn(|row| std::array::from_fn(|column| columns[column][row]));
        let expected = multiply(multiply(linear, source), transpose(linear));
        let actual = transformed.splats()[0].covariance();
        let actual = [
            [actual[0], actual[1], actual[2]],
            [actual[1], actual[3], actual[4]],
            [actual[2], actual[4], actual[5]],
        ];
        for row in 0..3 {
            for column in 0..3 {
                assert!((f64::from(actual[row][column]) - expected[row][column]).abs() < 1e-4);
            }
        }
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
