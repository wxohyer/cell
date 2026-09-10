use super::{Mat3, Mat4, Point3, Transform3, Vec3};

/// Double-precision quaternion [x,y,z,w] from intrinsic XYZ radians (qX * qY * qZ).
/// Finite angles are reduced before trigonometry; invalid input is explicitly rejected.
pub fn quaternion_from_euler_xyz_f64(angles: [f64; 3]) -> Option<[f64; 4]> {
    if !angles.iter().all(|v| v.is_finite()) {
        return None;
    }
    let [x, y, z] = angles.map(|v| (v % std::f64::consts::TAU) * 0.5);
    let (sx, cx) = x.sin_cos();
    let (sy, cy) = y.sin_cos();
    let (sz, cz) = z.sin_cos();
    let q = [
        sx * cy * cz + cx * sy * sz,
        cx * sy * cz - sx * cy * sz,
        cx * cy * sz + sx * sy * cz,
        cx * cy * cz - sx * sy * sz,
    ];
    let length = q.iter().fold(0.0_f64, |n, v| n.hypot(*v));
    Some(q.map(|v| v / length))
}
/// Deterministic inverse of intrinsic XYZ. At gimbal lock choose Z=0; returned radians
/// use X/Z in [-pi,pi] and Y in [-pi/2,pi/2]. Does not mutate the source quaternion.
pub fn quaternion_to_euler_xyz_f64(rotation: [f64; 4]) -> Option<[f64; 3]> {
    if !rotation.iter().all(|v| v.is_finite()) {
        return None;
    }
    let length = rotation.iter().fold(0.0_f64, |n, v| n.hypot(*v));
    if length == 0. || !length.is_finite() {
        return None;
    }
    let [x, y, z, w] = rotation.map(|v| v / length);
    let sin_y = (2. * (x * z + y * w)).clamp(-1., 1.);
    let cos_y = (1. - 2. * (y * y + z * z)).hypot(2. * (x * y - z * w));
    let angle_y = sin_y.atan2(cos_y);
    let (angle_x, angle_z) = if cos_y > 1e-12 {
        (
            (2. * (x * w - y * z)).atan2(1. - 2. * (x * x + y * y)),
            (2. * (z * w - x * y)).atan2(1. - 2. * (y * y + z * z)),
        )
    } else {
        ((2. * (y * z + x * w)).atan2(1. - 2. * (x * x + z * z)), 0.)
    };
    Some([angle_x, angle_y, angle_z])
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Quat {
    pub const IDENTITY: Self = Self::new(0.0, 0.0, 0.0, 1.0);

    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Self {
        let half = angle * 0.5;
        let (s, c) = half.sin_cos();
        let axis = axis.normalize_or_zero();
        Self::new(axis.x * s, axis.y * s, axis.z * s, c).normalize()
    }

    pub fn from_euler_xyz(x: f32, y: f32, z: f32) -> Self {
        let [x, y, z, w] =
            quaternion_from_euler_xyz_f64([f64::from(x), f64::from(y), f64::from(z)])
                .unwrap_or([0., 0., 0., 1.]);
        Self::new(x as f32, y as f32, z as f32, w as f32).normalize()
    }

    pub fn from_yaw_pitch_roll(yaw: f32, pitch: f32, roll: f32) -> Self {
        let qy = Self::from_axis_angle(Vec3::Y, yaw);
        let qx = Self::from_axis_angle(Vec3::X, pitch);
        let qz = Self::from_axis_angle(Vec3::Z, roll);
        (qy * qx * qz).normalize()
    }

    pub fn dot(self, rhs: Self) -> f32 {
        self.x.mul_add(
            rhs.x,
            self.y.mul_add(rhs.y, self.z.mul_add(rhs.z, self.w * rhs.w)),
        )
    }

    pub fn length_squared(self) -> f32 {
        self.dot(self)
    }

    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }

    pub fn normalize(self) -> Self {
        let len = self.length();
        if len > 1.0e-6 {
            self / len
        } else {
            Self::IDENTITY
        }
    }

    pub fn conjugate(self) -> Self {
        Self::new(-self.x, -self.y, -self.z, self.w)
    }

    pub fn inverse(self) -> Self {
        let len_sq = self.length_squared();
        if len_sq <= 1.0e-6 {
            Self::IDENTITY
        } else {
            self.conjugate() / len_sq
        }
    }

    fn hamilton_product(self, rhs: Self) -> Self {
        Self::new(
            self.w * rhs.x + self.x * rhs.w + self.y * rhs.z - self.z * rhs.y,
            self.w * rhs.y - self.x * rhs.z + self.y * rhs.w + self.z * rhs.x,
            self.w * rhs.z + self.x * rhs.y - self.y * rhs.x + self.z * rhs.w,
            self.w * rhs.w - self.x * rhs.x - self.y * rhs.y - self.z * rhs.z,
        )
    }

    pub fn rotate_vec3(self, v: Vec3) -> Vec3 {
        let qv = Vec3::new(self.x, self.y, self.z);
        let t = qv.cross(v) * 2.0;
        v + t * self.w + qv.cross(t)
    }

    pub fn rotate_point(self, p: Point3) -> Point3 {
        self.rotate_vec3(p.into()).into()
    }

    pub fn approx_eq(&self, other: &Self, epsilon: f32) -> bool {
        (self.x - other.x).abs() <= epsilon
            && (self.y - other.y).abs() <= epsilon
            && (self.z - other.z).abs() <= epsilon
            && (self.w - other.w).abs() <= epsilon
    }

    pub fn lerp(self, rhs: Self, t: f32) -> Self {
        (self + (rhs - self) * t).normalize()
    }

    pub fn nlerp(self, rhs: Self, t: f32) -> Self {
        let mut r = rhs;
        if self.dot(rhs) < 0.0 {
            r = Self::new(-rhs.x, -rhs.y, -rhs.z, -rhs.w);
        }
        (self + (r - self) * t).normalize()
    }

    pub fn angle_to(self, rhs: Self) -> f32 {
        let d = self.dot(rhs).clamp(-1.0, 1.0);
        2.0 * d.acos()
    }

    pub fn to_mat3(self) -> Mat3 {
        let q = self.normalize();
        let (x2, y2, z2) = (q.x + q.x, q.y + q.y, q.z + q.z);
        let (xx, xy, xz) = (q.x * x2, q.x * y2, q.x * z2);
        let (yy, yz, zz) = (q.y * y2, q.y * z2, q.z * z2);
        let (wx, wy, wz) = (q.w * x2, q.w * y2, q.w * z2);

        Mat3::from_cols(
            Vec3::new(1.0 - (yy + zz), xy + wz, xz - wy),
            Vec3::new(xy - wz, 1.0 - (xx + zz), yz + wx),
            Vec3::new(xz + wy, yz - wx, 1.0 - (xx + yy)),
        )
    }

    pub fn to_mat4(self) -> Mat4 {
        self.to_mat3().to_mat4()
    }

    pub fn slerp(self, rhs: Self, t: f32) -> Self {
        let mut cos_theta = self.dot(rhs);
        let mut rhs = rhs;

        if cos_theta < 0.0 {
            cos_theta = -cos_theta;
            rhs = Self::new(-rhs.x, -rhs.y, -rhs.z, -rhs.w);
        }

        if cos_theta > 0.9995 {
            return (self + (rhs - self) * t).normalize();
        }

        let theta = cos_theta.acos();
        let sin_theta = theta.sin();
        let w1 = ((1.0 - t) * theta).sin() / sin_theta;
        let w2 = (t * theta).sin() / sin_theta;
        (self * w1 + rhs * w2).normalize()
    }

    pub fn to_euler_xyz(self) -> (f32, f32, f32) {
        let [x, y, z] = quaternion_to_euler_xyz_f64([
            f64::from(self.x),
            f64::from(self.y),
            f64::from(self.z),
            f64::from(self.w),
        ])
        .unwrap_or([0.; 3]);
        (x as f32, y as f32, z as f32)
    }
}

impl std::ops::Add for Quat {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::new(
            self.x + rhs.x,
            self.y + rhs.y,
            self.z + rhs.z,
            self.w + rhs.w,
        )
    }
}

impl std::ops::Sub for Quat {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self::new(
            self.x - rhs.x,
            self.y - rhs.y,
            self.z - rhs.z,
            self.w - rhs.w,
        )
    }
}

impl std::ops::Mul<Self> for Quat {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self::Output {
        self.hamilton_product(rhs)
    }
}

impl std::ops::Mul<f32> for Quat {
    type Output = Self;

    fn mul(self, rhs: f32) -> Self::Output {
        Self::new(self.x * rhs, self.y * rhs, self.z * rhs, self.w * rhs)
    }
}

impl std::ops::Div<f32> for Quat {
    type Output = Self;

    fn div(self, rhs: f32) -> Self::Output {
        Self::new(self.x / rhs, self.y / rhs, self.z / rhs, self.w / rhs)
    }
}

impl std::ops::AddAssign for Quat {
    fn add_assign(&mut self, rhs: Self) {
        self.x += rhs.x;
        self.y += rhs.y;
        self.z += rhs.z;
        self.w += rhs.w;
    }
}

impl std::ops::SubAssign for Quat {
    fn sub_assign(&mut self, rhs: Self) {
        self.x -= rhs.x;
        self.y -= rhs.y;
        self.z -= rhs.z;
        self.w -= rhs.w;
    }
}

impl std::ops::MulAssign<Self> for Quat {
    fn mul_assign(&mut self, rhs: Self) {
        *self = *self * rhs;
    }
}

impl std::ops::MulAssign<f32> for Quat {
    fn mul_assign(&mut self, rhs: f32) {
        self.x *= rhs;
        self.y *= rhs;
        self.z *= rhs;
        self.w *= rhs;
    }
}

impl std::ops::DivAssign<f32> for Quat {
    fn div_assign(&mut self, rhs: f32) {
        self.x /= rhs;
        self.y /= rhs;
        self.z /= rhs;
        self.w /= rhs;
    }
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl From<Mat3> for Quat {
    fn from(mat: Mat3) -> Self {
        let m = mat.to_cols_array();
        let trace = m[0] + m[4] + m[8];
        if trace > 0.0 {
            let s = (trace + 1.0).sqrt() * 2.0;
            Self::new(
                (m[7] - m[5]) / s,
                (m[2] - m[6]) / s,
                (m[3] - m[1]) / s,
                0.25 * s,
            )
        } else if m[0] > m[4] && m[0] > m[8] {
            let s = (1.0 + m[0] - m[4] - m[8]).sqrt() * 2.0;
            Self::new(
                0.25 * s,
                (m[1] + m[3]) / s,
                (m[2] + m[6]) / s,
                (m[7] - m[5]) / s,
            )
        } else if m[4] > m[8] {
            let s = (1.0 + m[4] - m[0] - m[8]).sqrt() * 2.0;
            Self::new(
                (m[1] + m[3]) / s,
                0.25 * s,
                (m[5] + m[7]) / s,
                (m[2] - m[6]) / s,
            )
        } else {
            let s = (1.0 + m[8] - m[0] - m[4]).sqrt() * 2.0;
            Self::new(
                (m[2] + m[6]) / s,
                (m[5] + m[7]) / s,
                0.25 * s,
                (m[3] - m[1]) / s,
            )
        }
        .normalize()
    }
}

impl From<Mat4> for Quat {
    fn from(mat: Mat4) -> Self {
        Mat3::from_cols(
            Vec3::new(mat.cols[0].x, mat.cols[0].y, mat.cols[0].z),
            Vec3::new(mat.cols[1].x, mat.cols[1].y, mat.cols[1].z),
            Vec3::new(mat.cols[2].x, mat.cols[2].y, mat.cols[2].z),
        )
        .into()
    }
}

impl Transform3 for Quat {
    fn transform_point(&self, point: Point3) -> Point3 {
        self.rotate_vec3(point.into()).into()
    }

    fn transform_vector(&self, vector: Vec3) -> Vec3 {
        self.rotate_vec3(vector)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xyz_mixed_angles_match_composition_and_roundtrip_in_both_precisions() {
        for degrees in [
            [30., 40., 50.],
            [-20., -35., 130.],
            [17., 90., -46.],
            [17., -90., 46.],
            [25., 89.99999, 35.],
            [25., -89.99999, 35.],
        ] {
            let angles = degrees.map(f64::to_radians);
            let q = quaternion_from_euler_xyz_f64(angles).unwrap();
            let recovered = quaternion_to_euler_xyz_f64(q).unwrap();
            let again = quaternion_from_euler_xyz_f64(recovered).unwrap();
            let dot = q.into_iter().zip(again).map(|(a, b)| a * b).sum::<f64>();
            assert!((dot.abs() - 1.).abs() < 1e-12, "{degrees:?}: {recovered:?}");
            let expected = Quat::from_axis_angle(Vec3::X, angles[0] as f32)
                * Quat::from_axis_angle(Vec3::Y, angles[1] as f32)
                * Quat::from_axis_angle(Vec3::Z, angles[2] as f32);
            let actual = Quat::from_euler_xyz(angles[0] as f32, angles[1] as f32, angles[2] as f32);
            assert!((expected.dot(actual).abs() - 1.).abs() < 1e-6);
            let (x, y, z) = actual.to_euler_xyz();
            let again = Quat::from_euler_xyz(x, y, z);
            assert!((again.dot(actual).abs() - 1.).abs() < 1e-6);
        }
        let input = [30., 40., 50.].map(f64::to_radians);
        let output =
            quaternion_to_euler_xyz_f64(quaternion_from_euler_xyz_f64(input).unwrap()).unwrap();
        for i in 0..3 {
            assert!((input[i] - output[i]).abs() < 1e-12);
        }
        let tiny = quaternion_from_euler_xyz_f64([-1e-15, 0., 0.]).unwrap();
        assert!(tiny[0] < 0.);
        assert!((quaternion_to_euler_xyz_f64(tiny).unwrap()[0] + 1e-15).abs() < 1e-28);
        assert!(quaternion_from_euler_xyz_f64([f64::NAN, 0., 0.]).is_none());
        assert!(quaternion_to_euler_xyz_f64([0.; 4]).is_none());
        assert!(quaternion_to_euler_xyz_f64([f64::INFINITY, 0., 0., 1.]).is_none());
    }

    #[test]
    fn quat_axis_angle_rotation() {
        let q = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        let v = Vec3::new(1.0, 0.0, 0.0);
        let result = q.rotate_vec3(v);
        assert!((result.x.abs() < 1.0e-4) && ((result.y - 1.0).abs() < 1.0e-4));
    }

    #[test]
    fn quat_yaw_pitch_roll_matches_axis_angle() {
        let yaw = 0.3;
        let pitch = -0.5;
        let roll = 1.2;
        let q = Quat::from_yaw_pitch_roll(yaw, pitch, roll);
        let composed = Quat::from_axis_angle(Vec3::Y, yaw)
            * Quat::from_axis_angle(Vec3::X, pitch)
            * Quat::from_axis_angle(Vec3::Z, roll);
        assert!(q.dot(composed.normalize()).abs() > 0.999);
    }

    #[test]
    fn quat_transform_trait_rotates_vector() {
        let quat = Quat::from_axis_angle(Vec3::Y, std::f32::consts::FRAC_PI_2);
        let vec = Vec3::new(1.0, 0.0, 0.0);
        let rotated = quat.transform_vector(vec);
        assert!((rotated.z + 1.0).abs() < 1.0e-4);
        assert!(rotated.x.abs() < 1.0e-4);
    }

    #[test]
    fn quat_slerp_midpoint_is_between_inputs() {
        let a = Quat::from_axis_angle(Vec3::Z, 0.0);
        let b = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        let mid = a.slerp(b, 0.5);
        let expected = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_4);
        assert!(mid.approx_eq(&expected, 1.0e-4));
    }
}
