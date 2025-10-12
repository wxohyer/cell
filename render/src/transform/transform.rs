#[derive(Debug, Clone, Copy)]
pub struct Transform2D {
    pub position: Point2, // 平移
    pub rotation: f32,    // 弧度
    pub scale: Point2,    // 缩放
}
#[derive(Debug, Clone, Copy)]
pub struct Transform3D {
    pub position: Point3,
    pub rotation: Quaternion, // 用四元数存旋转更稳
    pub scale: Point3,
}

impl Transform2D {
    pub fn identity() -> Self {
        Self {
            position: Point2::new(0.0, 0.0),
            rotation: 0.0,
            scale: Point2::new(1.0, 1.0),
        }
    }

    /// 转换成 3x3 齐次矩阵
    pub fn to_matrix(&self) -> Mat3 {
        let (cos, sin) = (self.rotation.cos(), self.rotation.sin());
        let (sx, sy) = (self.scale.x, self.scale.y);
        Mat3::from_cols([
            [cos * sx, sin * sx, 0.0],
            [-sin * sy, cos * sy, 0.0],
            [self.position.x, self.position.y, 1.0],
        ])
    }

    /// 从矩阵分解（注意数值精度）
    pub fn from_matrix(m: &Mat3) -> Self {
        let pos = Point2::new(m[2][0], m[2][1]);
        let sx = (m[0][0].powi(2) + m[0][1].powi(2)).sqrt();
        let sy = (m[1][0].powi(2) + m[1][1].powi(2)).sqrt();
        let rot = m[0][0].atan2(m[1][0]);
        Self {
            position: pos,
            rotation: rot,
            scale: Point2::new(sx, sy),
        }
    }

    /// 变换一个点
    pub fn transform_point(&self, p: Point2) -> Point2 {
        self.to_matrix() * p
    }
}

impl Transform3D {
    pub fn identity() -> Self {
        Self {
            position: Point3::new(0.0, 0.0, 0.0),
            rotation: Quaternion::identity(),
            scale: Point3::new(1.0, 1.0, 1.0),
        }
    }

    /// 组合成 4x4 矩阵
    pub fn to_matrix(&self) -> Mat4 {
        Mat4::from_translation(self.position)
            * Mat4::from_quaternion(self.rotation)
            * Mat4::from_nonuniform_scale(self.scale.x, self.scale.y, self.scale.z)
    }

    /// 从矩阵分解
    pub fn from_matrix(m: &Mat4) -> Self {
        let (scale, rotation, position) = m.to_scale_rotation_translation();
        Self {
            position,
            rotation,
            scale,
        }
    }

    /// 变换一个点
    pub fn transform_point(&self, p: Point3) -> Point3 {
        (self.to_matrix() * p.extend(1.0)).truncate()
    }
}
