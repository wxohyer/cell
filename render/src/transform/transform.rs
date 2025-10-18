use math::core::{Mat3, Mat4, Point2, Point3, Quat, Vec2, Vec3, Vec4};

#[derive(Debug, Clone, Copy)]
pub struct Transform2D {
    pub position: Point2,
    pub rotation: f32,
    pub scale: Vec2,
}
/// Methods for 2D transformation
impl Transform2D {
    pub fn identity() -> Self {
        Self {
            position: Point2::new(0.0, 0.0),
            rotation: 0.0,
            scale: Vec2::new(1.0, 1.0),
        }
    }

    pub fn to_matrix(&self) -> Mat3 {
        let (sin, cos) = self.rotation.sin_cos();
        let (sx, sy) = (self.scale.x, self.scale.y);
        Mat3::from_cols(
            Vec3::new(cos * sx, sin * sx, 0.0),
            Vec3::new(-sin * sy, cos * sy, 0.0),
            Vec3::new(self.position.x, self.position.y, 1.0),
        )
    }

    pub fn from_matrix(matrix: &Mat3) -> Self {
        let cols = &matrix.cols;
        let sx = (cols[0].x * cols[0].x + cols[0].y * cols[0].y).sqrt();
        let sy = (cols[1].x * cols[1].x + cols[1].y * cols[1].y).sqrt();
        let rotation = cols[0].y.atan2(cols[0].x);
        Self {
            position: Point2::new(cols[2].x, cols[2].y),
            rotation,
            scale: Vec2::new(sx, sy),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Transform3D {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Transform3D {
    pub fn identity() -> Self {
        Self {
            translation: Vec3::new(0.0, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
    }

    pub fn new(translation: Vec3, rotation: Quat, scale: Vec3) -> Self {
        Self {
            translation,
            rotation,
            scale,
        }
    }

    pub fn to_matrix(&self) -> Mat4 {
        Mat4::compose(self.translation, self.rotation, self.scale)
    }

    pub fn from_matrix(matrix: &Mat4) -> Self {
        if let Some((translation, rotation, scale)) = matrix.decompose() {
            Self {
                translation,
                rotation,
                scale,
            }
        } else {
            Self::identity()
        }
    }

    pub fn transform_point(&self, point: Point3) -> Point3 {
        let matrix = self.to_matrix();
        let result = matrix.mul_vec4(Vec4::new(point.x, point.y, point.z, 1.0));
        Point3::new(result.x, result.y, result.z)
    }
}
