use super::{Mat3, Point3, Quat, Transform3, Vec3, Vec4};
use std::fmt;
/// 4x4 矩阵，采用列主序存储。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4 {
    /// Column-major storage.
    pub cols: [Vec4; 4],
}

impl Mat4 {
    pub const IDENTITY: Self = Self::from_cols(
        Vec4::new(1.0, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 1.0, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 1.0, 0.0),
        Vec4::new(0.0, 0.0, 0.0, 1.0),
    );

    pub const fn from_cols(c0: Vec4, c1: Vec4, c2: Vec4, c3: Vec4) -> Self {
        Self {
            cols: [c0, c1, c2, c3],
        }
    }

    pub fn from_rows(r0: Vec4, r1: Vec4, r2: Vec4, r3: Vec4) -> Self {
        Self::from_cols(
            Vec4::new(r0.x, r1.x, r2.x, r3.x),
            Vec4::new(r0.y, r1.y, r2.y, r3.y),
            Vec4::new(r0.z, r1.z, r2.z, r3.z),
            Vec4::new(r0.w, r1.w, r2.w, r3.w),
        )
    }

    pub fn to_cols_array(&self) -> [f32; 16] {
        [
            self.cols[0].x,
            self.cols[0].y,
            self.cols[0].z,
            self.cols[0].w,
            self.cols[1].x,
            self.cols[1].y,
            self.cols[1].z,
            self.cols[1].w,
            self.cols[2].x,
            self.cols[2].y,
            self.cols[2].z,
            self.cols[2].w,
            self.cols[3].x,
            self.cols[3].y,
            self.cols[3].z,
            self.cols[3].w,
        ]
    }

    pub fn to_cols_array_2d(&self) -> [[f32; 4]; 4] {
        [
            [
                self.cols[0].x,
                self.cols[0].y,
                self.cols[0].z,
                self.cols[0].w,
            ],
            [
                self.cols[1].x,
                self.cols[1].y,
                self.cols[1].z,
                self.cols[1].w,
            ],
            [
                self.cols[2].x,
                self.cols[2].y,
                self.cols[2].z,
                self.cols[2].w,
            ],
            [
                self.cols[3].x,
                self.cols[3].y,
                self.cols[3].z,
                self.cols[3].w,
            ],
        ]
    }

    /// Formats the matrix into a multi-line string, arranged by rows.
    pub fn to_pretty_string(&self) -> String {
        let rows = [
            [
                self.cols[0].x,
                self.cols[1].x,
                self.cols[2].x,
                self.cols[3].x,
            ],
            [
                self.cols[0].y,
                self.cols[1].y,
                self.cols[2].y,
                self.cols[3].y,
            ],
            [
                self.cols[0].z,
                self.cols[1].z,
                self.cols[2].z,
                self.cols[3].z,
            ],
            [
                self.cols[0].w,
                self.cols[1].w,
                self.cols[2].w,
                self.cols[3].w,
            ],
        ];
        rows.iter()
            .map(|row| {
                format!(
                    "[{:>10.4}, {:>10.4}, {:>10.4}, {:>10.4}]",
                    row[0], row[1], row[2], row[3]
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn to_rows_array(&self) -> [f32; 16] {
        let c = &self.cols;
        [
            c[0].x, c[1].x, c[2].x, c[3].x, //
            c[0].y, c[1].y, c[2].y, c[3].y, //
            c[0].z, c[1].z, c[2].z, c[3].z, //
            c[0].w, c[1].w, c[2].w, c[3].w, //
        ]
    }

    pub fn transpose(self) -> Self {
        Self::from_rows(self.cols[0], self.cols[1], self.cols[2], self.cols[3])
    }

    pub fn determinant(self) -> f32 {
        let m = self.to_cols_array();
        let m00 = m[0];
        let m01 = m[1];
        let m02 = m[2];
        let m03 = m[3];
        let m10 = m[4];
        let m11 = m[5];
        let m12 = m[6];
        let m13 = m[7];
        let m20 = m[8];
        let m21 = m[9];
        let m22 = m[10];
        let m23 = m[11];
        let m30 = m[12];
        let m31 = m[13];
        let m32 = m[14];
        let m33 = m[15];

        m00 * (m11 * (m22 * m33 - m23 * m32) - m12 * (m21 * m33 - m23 * m31)
            + m13 * (m21 * m32 - m22 * m31))
            - m10
                * (m01 * (m22 * m33 - m23 * m32) - m02 * (m21 * m33 - m23 * m31)
                    + m03 * (m21 * m32 - m22 * m31))
            + m20
                * (m01 * (m12 * m33 - m13 * m32) - m02 * (m11 * m33 - m13 * m31)
                    + m03 * (m11 * m32 - m12 * m31))
            - m30
                * (m01 * (m12 * m23 - m13 * m22) - m02 * (m11 * m23 - m13 * m21)
                    + m03 * (m11 * m22 - m12 * m21))
    }

    pub fn try_inverse(self) -> Option<Self> {
        if !self.is_finite() {
            return None;
        }

        let mut m = self.to_rows_array().map(f64::from);
        let mut inv = Self::IDENTITY.to_rows_array().map(f64::from);
        let mut scales: [f64; 4] = std::array::from_fn(|row| {
            m[row * 4..row * 4 + 4]
                .iter()
                .fold(0.0_f64, |scale, v| scale.max(v.abs()))
        });
        if scales.contains(&0.) {
            return None;
        }

        for i in 0..4 {
            // Find pivot.
            let mut pivot = i;
            let mut pivot_val = m[i * 4 + i].abs() / scales[i];
            for row in (i + 1)..4 {
                let value = m[row * 4 + i].abs() / scales[row];
                if value > pivot_val {
                    pivot = row;
                    pivot_val = value;
                }
            }

            if pivot_val == 0. || !pivot_val.is_finite() {
                return None;
            }

            if pivot != i {
                scales.swap(i, pivot);
                for col in 0..4 {
                    m.swap(i * 4 + col, pivot * 4 + col);
                    inv.swap(i * 4 + col, pivot * 4 + col);
                }
            }

            let diag = m[i * 4 + i];
            for col in 0..4 {
                m[i * 4 + col] /= diag;
                inv[i * 4 + col] /= diag;
            }

            for row in 0..4 {
                if row == i {
                    continue;
                }
                let factor = m[row * 4 + i];
                for col in 0..4 {
                    m[row * 4 + col] -= factor * m[i * 4 + col];
                    inv[row * 4 + col] -= factor * inv[i * 4 + col];
                }
            }
        }

        let inv = inv.map(|v| v as f32);
        if !inv.iter().all(|v| v.is_finite()) {
            return None;
        }
        Some(Self::from_rows(
            Vec4::new(inv[0], inv[1], inv[2], inv[3]),
            Vec4::new(inv[4], inv[5], inv[6], inv[7]),
            Vec4::new(inv[8], inv[9], inv[10], inv[11]),
            Vec4::new(inv[12], inv[13], inv[14], inv[15]),
        ))
    }

    pub fn inverse(self) -> Option<Self> {
        self.try_inverse()
    }

    pub fn mul_vec4(&self, v: Vec4) -> Vec4 {
        self.cols[0] * v.x + self.cols[1] * v.y + self.cols[2] * v.z + self.cols[3] * v.w
    }

    pub fn mul_mat4(&self, rhs: &Self) -> Self {
        let c0 = self.mul_vec4(rhs.cols[0]);
        let c1 = self.mul_vec4(rhs.cols[1]);
        let c2 = self.mul_vec4(rhs.cols[2]);
        let c3 = self.mul_vec4(rhs.cols[3]);
        Self::from_cols(c0, c1, c2, c3)
    }

    pub fn transform_point3(&self, point: Point3) -> Point3 {
        let v = Vec4::new(point.x, point.y, point.z, 1.0);
        let result = self.mul_vec4(v);
        let inv_w = if result.w.abs() > 1.0e-6 {
            1.0 / result.w
        } else {
            1.0
        };
        Point3::new(result.x * inv_w, result.y * inv_w, result.z * inv_w)
    }

    pub fn transform_vector3(&self, vector: Vec3) -> Vec3 {
        let v = Vec4::new(vector.x, vector.y, vector.z, 0.0);
        let result = self.mul_vec4(v);
        Vec3::new(result.x, result.y, result.z)
    }

    pub fn translation(translation: Vec3) -> Self {
        Self::from_cols(
            Vec4::new(1.0, 0.0, 0.0, 0.0),
            Vec4::new(0.0, 1.0, 0.0, 0.0),
            Vec4::new(0.0, 0.0, 1.0, 0.0),
            Vec4::new(translation.x, translation.y, translation.z, 1.0),
        )
    }

    pub fn scale(scale: Vec3) -> Self {
        Self::from_cols(
            Vec4::new(scale.x, 0.0, 0.0, 0.0),
            Vec4::new(0.0, scale.y, 0.0, 0.0),
            Vec4::new(0.0, 0.0, scale.z, 0.0),
            Vec4::new(0.0, 0.0, 0.0, 1.0),
        )
    }

    pub fn rotation_x(angle: f32) -> Self {
        let (s, c) = angle.sin_cos();
        Self::from_cols(
            Vec4::new(1.0, 0.0, 0.0, 0.0),
            Vec4::new(0.0, c, s, 0.0),
            Vec4::new(0.0, -s, c, 0.0),
            Vec4::new(0.0, 0.0, 0.0, 1.0),
        )
    }

    pub fn rotation_y(angle: f32) -> Self {
        let (s, c) = angle.sin_cos();
        Self::from_cols(
            Vec4::new(c, 0.0, -s, 0.0),
            Vec4::new(0.0, 1.0, 0.0, 0.0),
            Vec4::new(s, 0.0, c, 0.0),
            Vec4::new(0.0, 0.0, 0.0, 1.0),
        )
    }

    pub fn rotation_z(angle: f32) -> Self {
        let (s, c) = angle.sin_cos();
        Self::from_cols(
            Vec4::new(c, s, 0.0, 0.0),
            Vec4::new(-s, c, 0.0, 0.0),
            Vec4::new(0.0, 0.0, 1.0, 0.0),
            Vec4::new(0.0, 0.0, 0.0, 1.0),
        )
    }

    pub fn from_quat(quat: Quat) -> Self {
        quat.to_mat4()
    }

    pub fn from_yaw_pitch_roll(yaw: f32, pitch: f32, roll: f32) -> Self {
        Quat::from_yaw_pitch_roll(yaw, pitch, roll).to_mat4()
    }

    pub fn compose(translation: Vec3, rotation: Quat, scale: Vec3) -> Self {
        let rotation = rotation.to_mat3();
        let x = rotation.cols[0] * scale.x;
        let y = rotation.cols[1] * scale.y;
        let z = rotation.cols[2] * scale.z;
        Self::from_cols(
            Vec4::new(x.x, x.y, x.z, 0.0),
            Vec4::new(y.x, y.y, y.z, 0.0),
            Vec4::new(z.x, z.y, z.z, 0.0),
            Vec4::new(translation.x, translation.y, translation.z, 1.0),
        )
    }

    pub fn decompose(&self) -> Option<(Vec3, Quat, Vec3)> {
        let translation = Vec3::new(self.cols[3].x, self.cols[3].y, self.cols[3].z);

        let mut col0 = Vec3::new(self.cols[0].x, self.cols[0].y, self.cols[0].z);
        let mut col1 = Vec3::new(self.cols[1].x, self.cols[1].y, self.cols[1].z);
        let mut col2 = Vec3::new(self.cols[2].x, self.cols[2].y, self.cols[2].z);

        let scale_x = col0.length();
        let scale_y = col1.length();
        let mut scale_z = col2.length();
        if scale_x <= 1.0e-6 || scale_y <= 1.0e-6 || scale_z <= 1.0e-6 {
            return None;
        }

        col0 /= scale_x;
        col1 /= scale_y;
        col2 /= scale_z;

        if col0.cross(col1).dot(col2) < 0.0 {
            col2 = -col2;
            scale_z = -scale_z;
        }

        let rotation = Mat3::from_cols(col0, col1, col2);
        let rotation = Quat::from(rotation);
        Some((translation, rotation, Vec3::new(scale_x, scale_y, scale_z)))
    }

    pub fn from_mat3(mat: Mat3) -> Self {
        mat.to_mat4()
    }

    pub fn is_finite(&self) -> bool {
        self.cols
            .iter()
            .all(|c| c.x.is_finite() && c.y.is_finite() && c.z.is_finite() && c.w.is_finite())
    }

    /// Right-handed orthographic projection with WebGPU depth in [0, 1].
    pub fn orthographic_rh(
        left: f32,
        right: f32,
        bottom: f32,
        top: f32,
        near: f32,
        far: f32,
    ) -> Self {
        let width = right - left;
        let height = top - bottom;
        let depth = near - far;
        debug_assert!(width != 0. && height != 0. && depth != 0.);
        Self::from_cols(
            Vec4::new(2. / width, 0., 0., 0.),
            Vec4::new(0., 2. / height, 0., 0.),
            Vec4::new(0., 0., 1. / depth, 0.),
            Vec4::new(
                -(right + left) / width,
                -(top + bottom) / height,
                near / depth,
                1.,
            ),
        )
    }

    pub fn perspective_rh(fovy: f32, aspect: f32, near: f32, far: f32) -> Self {
        debug_assert!(aspect != 0.0);
        debug_assert!(far != near);
        let f = 1.0 / (0.5 * fovy).tan();
        let nf = 1.0 / (near - far);
        Self::from_cols(
            Vec4::new(f / aspect, 0.0, 0.0, 0.0),
            Vec4::new(0.0, f, 0.0, 0.0),
            Vec4::new(0.0, 0.0, far * nf, -1.0),
            Vec4::new(0.0, 0.0, (far * near) * nf, 0.0),
        )
    }

    pub fn perspective_rh_gl(fovy: f32, aspect: f32, near: f32, far: f32) -> Self {
        debug_assert!(aspect != 0.0);
        debug_assert!(far != near);
        let f = 1.0 / (0.5 * fovy).tan();
        let nf = 1.0 / (near - far);
        Self::from_cols(
            Vec4::new(f / aspect, 0.0, 0.0, 0.0),
            Vec4::new(0.0, f, 0.0, 0.0),
            Vec4::new(0.0, 0.0, (far + near) * nf, -1.0),
            Vec4::new(0.0, 0.0, (2.0 * far * near) * nf, 0.0),
        )
    }

    pub fn look_at_rh(eye: Point3, target: Point3, up: Vec3) -> Self {
        let dir = (target - eye).normalize_or_zero();
        Self::look_to_rh(eye, dir, up)
    }

    pub fn look_to_rh(eye: Point3, dir: Vec3, up: Vec3) -> Self {
        let f = dir.normalize_or_zero();
        let s = f.cross(up).normalize_or_zero();
        let u = s.cross(f);
        let eye_vec: Vec3 = eye.into();
        Self::from_cols(
            Vec4::new(s.x, u.x, -f.x, 0.0),
            Vec4::new(s.y, u.y, -f.y, 0.0),
            Vec4::new(s.z, u.z, -f.z, 0.0),
            Vec4::new(-eye_vec.dot(s), -eye_vec.dot(u), eye_vec.dot(f), 1.0),
        )
    }
}

impl Transform3 for Mat4 {
    fn transform_point(&self, point: Point3) -> Point3 {
        self.transform_point3(point)
    }

    fn transform_vector(&self, vector: Vec3) -> Vec3 {
        self.transform_vector3(vector)
    }
}

impl Default for Mat4 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl fmt::Display for Mat4 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_pretty_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orthographic_depth_and_large_inverse_roundtrip() {
        for (width, height, near, far, distance) in
            [(4., 2., 0.1, 100., 5.), (2e9, 1e9, 1e5, 4e10, 1e9)]
        {
            let projection = Mat4::orthographic_rh(
                -width * 0.5,
                width * 0.5,
                -height * 0.5,
                height * 0.5,
                near,
                far,
            );
            let n = projection.mul_vec4(Vec4::new(-width * 0.5, -height * 0.5, -near, 1.));
            let f = projection.mul_vec4(Vec4::new(width * 0.5, height * 0.5, -far, 1.));
            assert!((n - Vec4::new(-1., -1., 0., 1.)).length() < 1e-5);
            assert!((f - Vec4::new(1., 1., 1., 1.)).length() < 1e-5);
            for view in [
                Mat4::look_at_rh(
                    Point3::new(0., distance, 0.),
                    Point3::new(0., 0., 0.),
                    -Vec3::Z,
                ),
                Mat4::look_at_rh(
                    Point3::new(distance, distance, distance),
                    Point3::new(0., 0., 0.),
                    Vec3::Y,
                ),
            ] {
                let matrix = projection.mul_mat4(&view);
                let inv = matrix
                    .try_inverse()
                    .expect("large orthographic is invertible");
                for x in [-1., 0., 1.] {
                    for y in [-1., 0., 1.] {
                        for z in [0., 0.5, 0.999] {
                            let clip = Vec4::new(x, y, z, 1.);
                            let recovered = matrix.mul_vec4(inv.mul_vec4(clip));
                            assert!((recovered - clip).length() < 1e-4, "{recovered:?} {clip:?}");
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn inverse_distinguishes_small_pivots_singular_and_unrepresentable_results() {
        let swap = Mat4::from_rows(
            Vec4::new(0., 1e-10, 0., 0.),
            Vec4::new(2e-10, 0., 0., 0.),
            Vec4::new(0., 0., 3e-10, 0.),
            Vec4::new(0., 0., 0., 1.),
        );
        let product = swap.mul_mat4(&swap.try_inverse().unwrap());
        for (a, b) in product
            .to_rows_array()
            .into_iter()
            .zip(Mat4::IDENTITY.to_rows_array())
        {
            assert!((a - b).abs() < 1e-6);
        }
        assert!(
            Mat4::from_rows(
                Vec4::new(1., 0., 0., 0.),
                Vec4::new(1., 0., 0., 0.),
                Vec4::new(0., 0., 1., 0.),
                Vec4::new(0., 0., 0., 1.)
            )
            .try_inverse()
            .is_none()
        );
        assert!(
            Mat4::from_rows(
                Vec4::ZERO,
                Vec4::new(0., 1., 0., 0.),
                Vec4::new(0., 0., 1., 0.),
                Vec4::new(0., 0., 0., 1.)
            )
            .try_inverse()
            .is_none()
        );
        assert!(
            Mat4::from_rows(
                Vec4::new(1e-39, 0., 0., 0.),
                Vec4::new(0., 1., 0., 0.),
                Vec4::new(0., 0., 1., 0.),
                Vec4::new(0., 0., 0., 1.)
            )
            .try_inverse()
            .is_none()
        );
    }

    #[test]
    fn mat4_identity_transforms_point() {
        let point = Point3::new(1.0, 2.0, 3.0);
        assert_eq!(Mat4::IDENTITY.transform_point(point), point);
    }

    #[test]
    fn perspective_rh_maps_depth_to_0_to_1_range() {
        let proj = Mat4::perspective_rh(45f32.to_radians(), 16.0 / 9.0, 0.1, 100.0);
        let near = Vec4::new(0.0, 0.0, -0.1, 1.0);
        let far = Vec4::new(0.0, 0.0, -100.0, 1.0);

        let near_clip = proj.mul_vec4(near);
        let far_clip = proj.mul_vec4(far);

        let near_ndc = near_clip / near_clip.w;
        let far_ndc = far_clip / far_clip.w;

        assert!((0.0..=1.0).contains(&near_ndc.z));
        assert!((0.0..=1.0).contains(&far_ndc.z));
        assert!(near_ndc.z < far_ndc.z);
    }

    #[test]
    fn mat4_look_at_rh_matches_reference() {
        let eye = Point3::new(0.0, 5.0, -10.0);
        let target = Point3::new(0.0, 0.0, 0.0);
        let up = Vec3::new(0.0, 1.0, 0.0);
        let view = Mat4::look_at_rh(eye, target, up);
        // Analytic basis: right=(-1,0,0), up=(0,2,1)/sqrt(5),
        // backward=(0,1,-2)/sqrt(5); eye is 5*sqrt(5) from target.
        let r = 5.0_f32.sqrt();
        let expected = Mat4::from_cols(
            Vec4::new(-1.0, 0.0, 0.0, 0.0),
            Vec4::new(0.0, 2.0 / r, 1.0 / r, 0.0),
            Vec4::new(0.0, 1.0 / r, -2.0 / r, 0.0),
            Vec4::new(0.0, 0.0, -5.0 * r, 1.0),
        );
        let lhs = view.to_cols_array();
        let rhs = expected.to_cols_array();
        for (a, b) in lhs.iter().zip(rhs.iter()) {
            assert!((a - b).abs() < 1.0e-5);
        }
    }

    #[test]
    fn mat4_compose_decompose_roundtrip() {
        let translation = Vec3::new(2.0, -3.0, 5.0);
        let rotation = Quat::from_yaw_pitch_roll(0.2, -0.4, 1.0);
        let scale = Vec3::new(1.5, 0.8, 2.0);
        let matrix = Mat4::compose(translation, rotation, scale);
        let (t, r, s) = matrix.decompose().unwrap();
        assert!((t - translation).length() < 1.0e-4);
        assert!((s - scale).length() < 1.0e-4);
        assert!((r.length_squared() - 1.0).abs() < 1.0e-3);
    }

    #[test]
    fn mat4_inverse_and_transform_trait() {
        let translation = Vec3::new(4.0, -1.0, 3.0);
        let rotation = Quat::from_axis_angle(Vec3::Y, 0.5);
        let scale = Vec3::new(1.2, 2.0, 0.75);
        let matrix = Mat4::compose(translation, rotation, scale);
        let inverse = matrix.try_inverse().unwrap();
        let point = Point3::new(1.0, 2.0, -3.0);
        let transformed = matrix.transform_point(point);
        let recovered = inverse.transform_point(transformed);
        let recovered_vec: Vec3 = recovered.into();
        let original_vec = Vec3::new(1.0, 2.0, -3.0);
        assert!((recovered_vec - original_vec).length() < 1.0e-4);
    }

    #[test]
    fn mat4_inverse_rejects_non_finite_input() {
        for value in [f32::NAN, f32::INFINITY] {
            let mut matrix = Mat4::IDENTITY;
            matrix.cols[0].x = value;
            assert!(matrix.try_inverse().is_none());
        }
    }

    #[test]
    fn mat4_look_to_rh_maps_camera_basis() {
        let eye = Point3::new(3.0, 4.0, 5.0);
        // Non-unit direction/up must still produce the canonical camera basis.
        let view = Mat4::look_to_rh(eye, Vec3::new(0.0, 0.0, -2.0), Vec3::new(0.0, 3.0, 0.0));
        for (world, expected) in [
            (eye, Point3::new(0.0, 0.0, 0.0)),
            (Point3::new(3.0, 4.0, 3.0), Point3::new(0.0, 0.0, -2.0)),
            (Point3::new(4.0, 4.0, 5.0), Point3::new(1.0, 0.0, 0.0)),
            (Point3::new(3.0, 5.0, 5.0), Point3::new(0.0, 1.0, 0.0)),
        ] {
            let actual = view.transform_point(world);
            assert!((actual.x - expected.x).abs() < 1.0e-5);
            assert!((actual.y - expected.y).abs() < 1.0e-5);
            assert!((actual.z - expected.z).abs() < 1.0e-5);
        }
    }

    #[test]
    fn mat4_pretty_string_matches_expected_layout() {
        let mat = Mat4::from_cols(
            Vec4::new(1.0, 5.0, 9.0, 13.0),
            Vec4::new(2.0, 6.0, 10.0, 14.0),
            Vec4::new(3.0, 7.0, 11.0, 15.0),
            Vec4::new(4.0, 8.0, 12.0, 16.0),
        );
        println!("{}", mat);
        let expected = "[    1.0000,     2.0000,     3.0000,     4.0000]\n\
[    5.0000,     6.0000,     7.0000,     8.0000]\n\
[    9.0000,    10.0000,    11.0000,    12.0000]\n\
[   13.0000,    14.0000,    15.0000,    16.0000]";
        assert_eq!(mat.to_pretty_string(), expected);
        assert_eq!(format!("{}", mat), expected);
    }
}
