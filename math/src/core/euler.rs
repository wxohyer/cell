use super::{Quat, Vec3};
/// 旋转顺序枚举，定义了欧拉角的旋转顺序。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RotationOrder {
    XYZ,
    XZY,
    YXZ,
    YZX,
    ZXY,
    ZYX,
}
/// 欧拉角表示，包含绕 X、Y、Z 轴的旋转角度和旋转顺序。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Euler {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub order: RotationOrder,
}
/// 欧拉角相关的方法实现。
impl Euler {
    pub const fn new(x: f32, y: f32, z: f32, order: RotationOrder) -> Self {
        Self { x, y, z, order }
    }

    pub fn to_quat(self) -> Quat {
        use RotationOrder::*;

        let rot = |axis: char, angle: f32| match axis {
            'X' => Quat::from_axis_angle(Vec3::X, angle),
            'Y' => Quat::from_axis_angle(Vec3::Y, angle),
            'Z' => Quat::from_axis_angle(Vec3::Z, angle),
            _ => Quat::IDENTITY,
        };

        let order = match self.order {
            XYZ => ['X', 'Y', 'Z'],
            XZY => ['X', 'Z', 'Y'],
            YXZ => ['Y', 'X', 'Z'],
            YZX => ['Y', 'Z', 'X'],
            ZXY => ['Z', 'X', 'Y'],
            ZYX => ['Z', 'Y', 'X'],
        };

        let angles = |axis: char| match axis {
            'X' => self.x,
            'Y' => self.y,
            'Z' => self.z,
            _ => 0.0,
        };

        let mut q = Quat::IDENTITY;
        for axis in order {
            q = q.mul(rot(axis, angles(axis)));
        }
        q.normalize()
    }

    pub fn to_mat3(self) -> super::Mat3 {
        self.to_quat().to_mat3()
    }

    pub fn to_mat4(self) -> super::Mat4 {
        self.to_quat().to_mat4()
    }
}

/// 默认实现，初始化为零角度和默认旋转顺序 XYZ。
impl Default for Euler {
    fn default() -> Self {
        Self::new(0.0, 0.0, 0.0, RotationOrder::XYZ)
    }
}
