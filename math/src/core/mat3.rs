use super::{Vec3, Vec4};
use std::fmt;
/// 3x3 矩阵，采用列主序存储。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat3 {
    /// Column-major storage.
    pub cols: [Vec3; 3],
}

impl Mat3 {
    pub const IDENTITY: Self = Self::from_cols(Vec3::X, Vec3::Y, Vec3::Z);

    pub const fn from_cols(c0: Vec3, c1: Vec3, c2: Vec3) -> Self {
        Self { cols: [c0, c1, c2] }
    }

    pub fn from_rows(r0: Vec3, r1: Vec3, r2: Vec3) -> Self {
        Self::from_cols(
            Vec3::new(r0.x, r1.x, r2.x),
            Vec3::new(r0.y, r1.y, r2.y),
            Vec3::new(r0.z, r1.z, r2.z),
        )
    }

    pub fn to_cols_array(&self) -> [f32; 9] {
        [
            self.cols[0].x,
            self.cols[0].y,
            self.cols[0].z,
            self.cols[1].x,
            self.cols[1].y,
            self.cols[1].z,
            self.cols[2].x,
            self.cols[2].y,
            self.cols[2].z,
        ]
    }

    pub fn mul_vec3(&self, v: Vec3) -> Vec3 {
        self.cols[0] * v.x + self.cols[1] * v.y + self.cols[2] * v.z
    }

    pub fn mul_mat3(&self, rhs: &Self) -> Self {
        let c0 = self.mul_vec3(rhs.cols[0]);
        let c1 = self.mul_vec3(rhs.cols[1]);
        let c2 = self.mul_vec3(rhs.cols[2]);
        Self::from_cols(c0, c1, c2)
    }

    pub fn transpose(self) -> Self {
        Self::from_rows(self.cols[0], self.cols[1], self.cols[2])
    }

    pub fn determinant(self) -> f32 {
        let m = self.to_cols_array();
        m[0] * (m[4] * m[8] - m[7] * m[5])
            - m[3] * (m[1] * m[8] - m[7] * m[2])
            + m[6] * (m[1] * m[5] - m[4] * m[2])
    }

    pub fn inverse(self) -> Option<Self> {
        let det = self.determinant();
        if det.abs() <= 1.0e-6 {
            return None;
        }
        let m = self.to_cols_array();
        let inv_det = 1.0 / det;

        let c0 = Vec3::new(
            (m[4] * m[8] - m[7] * m[5]) * inv_det,
            (m[7] * m[2] - m[1] * m[8]) * inv_det,
            (m[1] * m[5] - m[4] * m[2]) * inv_det,
        );
        let c1 = Vec3::new(
            (m[6] * m[5] - m[3] * m[8]) * inv_det,
            (m[0] * m[8] - m[6] * m[2]) * inv_det,
            (m[3] * m[2] - m[0] * m[5]) * inv_det,
        );
        let c2 = Vec3::new(
            (m[3] * m[7] - m[6] * m[4]) * inv_det,
            (m[6] * m[1] - m[0] * m[7]) * inv_det,
            (m[0] * m[4] - m[3] * m[1]) * inv_det,
        );
        Some(Self::from_cols(c0, c1, c2))
    }

    pub fn approx_eq(&self, other: &Self, epsilon: f32) -> bool {
        let lhs = self.to_cols_array();
        let rhs = other.to_cols_array();
        lhs.iter()
            .zip(rhs.iter())
            .all(|(a, b)| (a - b).abs() <= epsilon)
    }

    pub fn to_mat4(self) -> super::Mat4 {
        super::Mat4::from_cols(
            Vec4::new(self.cols[0].x, self.cols[0].y, self.cols[0].z, 0.0),
            Vec4::new(self.cols[1].x, self.cols[1].y, self.cols[1].z, 0.0),
            Vec4::new(self.cols[2].x, self.cols[2].y, self.cols[2].z, 0.0),
            Vec4::new(0.0, 0.0, 0.0, 1.0),
        )
    }

    /// Formats the matrix into a multi-line string, arranged by rows.
    pub fn to_pretty_string(&self) -> String {
        let rows = [
            [self.cols[0].x, self.cols[1].x, self.cols[2].x],
            [self.cols[0].y, self.cols[1].y, self.cols[2].y],
            [self.cols[0].z, self.cols[1].z, self.cols[2].z],
        ];
        rows.iter()
            .map(|row| {
                format!(
                    "[{:>10.4}, {:>10.4}, {:>10.4}]",
                    row[0], row[1], row[2]
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Default for Mat3 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl fmt::Display for Mat3 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_pretty_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mat3_identity_mul_vec() {
        let v = Vec3::new(2.0, -3.0, 0.5);
        assert_eq!(Mat3::IDENTITY.mul_vec3(v), v);
    }

    #[test]
    fn mat3_inverse_returns_identity() {
        let rotation = Mat3::from_rows(
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let inverse = rotation.inverse().expect("matrix should be invertible");
        let product = rotation.mul_mat3(&inverse);
        assert!(product.approx_eq(&Mat3::IDENTITY, 1.0e-4));
    }

    #[test]
    fn mat3_pretty_string_matches_expected_layout() {
        let mat = Mat3::from_cols(
            Vec3::new(1.0, 5.0, 9.0),
            Vec3::new(2.0, 6.0, 10.0),
            Vec3::new(3.0, 7.0, 11.0),
        );
        let expected = "[    1.0000,     2.0000,     3.0000]\n\
[    5.0000,     6.0000,     7.0000]\n\
[    9.0000,    10.0000,    11.0000]";
        assert_eq!(mat.to_pretty_string(), expected);
        assert_eq!(format!("{}", mat), expected);
    }
}
