//! Double-precision affine transforms. Composition preserves shear and authoring precision.
use std::ops::Mul;

/// Three basis columns and one translation column (96 bytes, column-major).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine3d {
    columns: [[f64; 3]; 4],
}
impl Affine3d {
    pub const IDENTITY: Self = Self {
        columns: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [0., 0., 0.]],
    };
    pub const fn from_columns(columns: [[f64; 3]; 4]) -> Self {
        Self { columns }
    }
    pub const fn columns(self) -> [[f64; 3]; 4] {
        self.columns
    }
    /// Quaternion order is x,y,z,w. The caller supplies a normalized rotation.
    pub fn from_scale_rotation_translation(
        scale: [f64; 3],
        rotation: [f64; 4],
        translation: [f64; 3],
    ) -> Self {
        let [x, y, z, w] = rotation;
        let [sx, sy, sz] = scale;
        Self::from_columns([
            [
                (1. - 2. * (y * y + z * z)) * sx,
                2. * (x * y + z * w) * sx,
                2. * (x * z - y * w) * sx,
            ],
            [
                2. * (x * y - z * w) * sy,
                (1. - 2. * (x * x + z * z)) * sy,
                2. * (y * z + x * w) * sy,
            ],
            [
                2. * (x * z + y * w) * sz,
                2. * (y * z - x * w) * sz,
                (1. - 2. * (x * x + y * y)) * sz,
            ],
            translation,
        ])
    }
    pub fn is_finite(self) -> bool {
        self.columns.iter().flatten().all(|v| v.is_finite())
    }
    pub fn transform_vector(self, vector: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|row| {
            self.columns[0][row] * vector[0]
                + self.columns[1][row] * vector[1]
                + self.columns[2][row] * vector[2]
        })
    }
    pub fn transform_point(self, point: [f64; 3]) -> [f64; 3] {
        let vector = self.transform_vector(point);
        std::array::from_fn(|row| vector[row] + self.columns[3][row])
    }
    /// Projects a camera-relative affine matrix to the GPU's column-major f32 convention.
    /// Subtraction happens in f64 before conversion. Overflow is an explicit failure.
    pub fn relative_columns_f32(self, origin: [f64; 3]) -> Option<[[f32; 4]; 4]> {
        let mut columns = [[0_f32; 4]; 4];
        for (column, out) in columns.iter_mut().enumerate() {
            for (row, target) in out[..3].iter_mut().enumerate() {
                let value = self.columns[column][row] - if column == 3 { origin[row] } else { 0. };
                *target = value as f32;
                if !target.is_finite() {
                    return None;
                }
            }
        }
        columns[3][3] = 1.;
        Some(columns)
    }
    pub fn determinant(self) -> f64 {
        let [a, b, c, _] = self.columns;
        a[0] * (b[1] * c[2] - b[2] * c[1]) - b[0] * (a[1] * c[2] - a[2] * c[1])
            + c[0] * (a[1] * b[2] - a[2] * b[1])
    }
    /// Invert a finite affine transform without dropping the authored translation precision.
    pub fn try_inverse(self) -> Option<Self> {
        let [a, b, c, t] = self.columns;
        let det = self.determinant();
        if !det.is_finite() || det.abs() < 1e-15 {
            return None;
        }
        let inv_det = 1. / det;
        let cross = |u: [f64; 3], v: [f64; 3]| {
            [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ]
        };
        // These cofactors are the inverse's rows. Storage is column-major.
        let rows = [
            cross(b, c).map(|v| v * inv_det),
            cross(c, a).map(|v| v * inv_det),
            cross(a, b).map(|v| v * inv_det),
        ];
        let [ia, ib, ic] =
            std::array::from_fn(|column| std::array::from_fn(|row| rows[row][column]));
        let inverse = Self::from_columns([ia, ib, ic, [0.; 3]]);
        let translation = inverse.transform_vector(t).map(|v| -v);
        let inverse = Self::from_columns([ia, ib, ic, translation]);
        inverse.is_finite().then_some(inverse)
    }
}
impl Default for Affine3d {
    fn default() -> Self {
        Self::IDENTITY
    }
}
impl Mul for Affine3d {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        Self::from_columns([
            self.transform_vector(rhs.columns[0]),
            self.transform_vector(rhs.columns[1]),
            self.transform_vector(rhs.columns[2]),
            self.transform_point(rhs.columns[3]),
        ])
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn close(a: [f64; 3], b: [f64; 3]) {
        for (a, b) in a.into_iter().zip(b) {
            assert!((a - b).abs() < 1e-12, "{a} != {b}");
        }
    }
    #[test]
    fn scale_rotation_translation_have_column_major_order() {
        let half = std::f64::consts::FRAC_PI_4;
        let matrix = Affine3d::from_scale_rotation_translation(
            [2., 3., 4.],
            [0., 0., half.sin(), half.cos()],
            [5., 6., 7.],
        );
        close(matrix.transform_point([1., 0., 0.]), [5., 8., 7.]);
        close(matrix.transform_vector([0., 1., 0.]), [-3., 0., 0.]);
        assert!((matrix.determinant() - 24.).abs() < 1e-12);
    }
    #[test]
    fn hierarchy_composition_preserves_shear_and_order() {
        let parent =
            Affine3d::from_scale_rotation_translation([2., 1., 1.], [0., 0., 0., 1.], [1., 0., 0.]);
        let half = std::f64::consts::FRAC_PI_8;
        let child = Affine3d::from_scale_rotation_translation(
            [1., 1., 1.],
            [0., 0., half.sin(), half.cos()],
            [0., 3., 0.],
        );
        let world = parent * child;
        let cols = world.columns();
        let dot: f64 = cols[0].into_iter().zip(cols[1]).map(|(a, b)| a * b).sum();
        assert!(dot.abs() > 1.);
        close(
            world.transform_point([1., 2., 3.]),
            parent.transform_point(child.transform_point([1., 2., 3.])),
        );
        assert_ne!(world, child * parent);
    }
    #[test]
    fn camera_relative_conversion_preserves_small_offsets_at_large_origins() {
        let matrix = Affine3d::from_scale_rotation_translation(
            [1.; 3],
            [0., 0., 0., 1.],
            [1e12 + 0.125, 1e12 + 0.25, -1e12 + 0.5],
        );
        let columns = matrix.relative_columns_f32([1e12, 1e12, -1e12]).unwrap();
        assert_eq!(columns[3], [0.125, 0.25, 0.5, 1.]);
        assert_eq!(std::mem::size_of::<Affine3d>(), 96);
    }
    #[test]
    fn reflection_and_nonfinite_gpu_projection_are_explicit() {
        let reflection =
            Affine3d::from_scale_rotation_translation([-2., 3., 4.], [0., 0., 0., 1.], [0.; 3]);
        assert_eq!(reflection.determinant(), -24.);
        assert!(reflection.is_finite());
        let huge = Affine3d::from_scale_rotation_translation([1e100; 3], [0., 0., 0., 1.], [0.; 3]);
        assert!(huge.is_finite());
        assert!(huge.relative_columns_f32([0.; 3]).is_none());
        assert!(
            reflection
                .relative_columns_f32([f64::NAN, 0., 0.])
                .is_none()
        );
        let transform = Affine3d::from_scale_rotation_translation(
            [2., 3., 4.],
            [0., 0., 0.382683432365, 0.923879532511],
            [5., -2., 7.],
        );
        let inverse = transform.try_inverse().unwrap();
        let identity = transform * inverse;
        assert!((identity.transform_point([1., 2., 3.])[0] - 1.).abs() < 1e-9);
        assert!((identity.transform_point([1., 2., 3.])[1] - 2.).abs() < 1e-9);
        assert!((identity.transform_point([1., 2., 3.])[2] - 3.).abs() < 1e-9);
        let reverse = inverse * transform;
        assert!((reverse.transform_point([1., 2., 3.])[0] - 1.).abs() < 1e-9);
        assert!((reverse.transform_point([1., 2., 3.])[1] - 2.).abs() < 1e-9);
        assert!((reverse.transform_point([1., 2., 3.])[2] - 3.).abs() < 1e-9);
    }
}
